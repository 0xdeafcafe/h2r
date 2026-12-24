//! Object lighting cache lookup and the render setup's lighting copies.
//! The view's light samples before the setup are the game thread's
//! (`light_pass`). The frame path's refresh reads what the sim published
//! with each object (`ObjectRecord::class`, `light`, `pass`): the scene
//! lighting, the active structure's lights and the pass's answer are not
//! read from the arena.

use super::staged::Staged;
use super::*;
use engine::light_constants::{Error, Fpu};
use engine::render::object_lighting;
use frame_scene::{LightClass, LightPass, SourceLight};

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
        _ => Refusal::Unsupported(UnsupportedRefusal::LightPort(e)),
    }
}

/// The object's lighting record (`0x0003ddd0`,
/// [`object_lighting::record`]): its own, a new one or the oldest taken
/// over. A full cache with nothing old enough gives none, which the guest
/// body owns. An overlay that holds the walk's records (the frame path)
/// answers from them ([`walk_record`]) and never reads the cache.
pub(super) fn cache(m: &mut Staged<'_>, handle: u32) -> Result<u32> {
    if m.records().is_some() {
        return walk_record(m, handle);
    }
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

/// `handle`'s record in the walk's own ([`super::cache_store`]): the one
/// the walk made, else the record the sim published, else a new one as
/// `0x0003ddd0` makes it. An object the sim did not publish has none.
fn walk_record(m: &mut Staged<'_>, handle: u32) -> Result<u32> {
    let records = m.records().ok_or(Refusal::Layout)?;
    if let Some(entry) = records.find(handle) {
        return Ok(entry);
    }
    let published = records
        .published()
        .get(handle)
        .ok_or(Refusal::Lighting(LightingRefusal::Unpublished { object: handle }))?;
    let made = published.cache.as_ref().map(super::cache_store::image);
    let records = m.records_mut().ok_or(Refusal::Layout)?;
    if let Some(bytes) = made {
        return records.insert(handle, bytes);
    }
    let entry = records.insert(handle, Box::new([0; super::cache_store::RECORD as usize]))?;
    let body = Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, handle)?;
    object_lighting::init(m, entry, handle, SETUP_FPU).map_err(refused)?;
    object_lighting::colours_at(m, body, entry, SETUP_FPU).map_err(refused)?;
    Ok(entry)
}

pub(super) fn refresh(
    m: &mut Staged<'_>,
    handle: u32,
    body: u32,
    refresh_colours: bool,
    entry: u32,
    frame: u32,
    pixels: f32,
) -> Result<()> {
    // A published sample can reach the walk before its initial colours.
    // Static colours have no function to trigger another refresh. Complete
    // only an empty copy from the body's current RGBs, as a new record does.
    // Each slot occupies two RGB triples (initial and current) in the body.
    if refresh_colours
        || (m.records().is_some() && m.u16(at(body, 0x124)?)? >= 24 && m.u8(at(entry, 0xb8)?)? == 0)
    {
        object_lighting::colours_at(m, body, entry, SETUP_FPU).map_err(refused)?;
    }
    // The frame path: the class, the light and the pass's answer the sim
    // published with the object.
    let source = if let Some(records) = m.records() {
        let record = records.published().get(handle)
            .ok_or(Refusal::Lighting(LightingRefusal::Unpublished { object: handle }))?;
        match record.class {
            LightClass::Scene | LightClass::Structure(_) => {
                return match record.light.as_ref() {
                    Some(SourceLight::Light(light)) => Ok(m.write(at(entry, 0x54)?, light)?),
                    Some(&SourceLight::OutOfRange { index, count }) => {
                        Err(Refusal::Lighting(LightingRefusal::BspLight { object: handle, index, count }))
                    }
                    None => Err(Refusal::Memory),
                };
            }
            LightClass::Own => {
                return own_sample(m, handle, body, entry, frame, pixels, record.pass.unwrap_or(LightPass::NotRun));
            }
            LightClass::Child { root } => child_sample(m, handle, entry, root)?,
        }
    } else if m.u8(at(body, 7)?)? & 1 != 0 {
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
                let pass = super::light_pass::published(frame, handle);
                return own_sample(m, handle, body, entry, frame, pixels, pass);
            }
            // Only the guest needs to validate the root in the pool.
            // The walk's cache is keyed by the full published handle.
            Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, root)?;
            child_sample(m, handle, entry, root)?
        }
    };
    let mut light = [0; frame_scene::LIGHT_BYTES];
    m.read(source, &mut light)?;
    m.write(at(entry, 0x54)?, &light)?;
    Ok(())
}

/// A root lit by its own record: what the view's lighting step (`pass`)
/// left it. A root the step did not refresh whose sample is due is a
/// refusal naming why.
fn own_sample(
    m: &mut Staged<'_>,
    handle: u32,
    body: u32,
    entry: u32,
    frame: u32,
    pixels: f32,
    pass: LightPass,
) -> Result<()> {
    let Some(cause) = SampleCause::of(pass) else {
        return Ok(());
    };
    match light_sample(m, entry, body, frame, pixels)? {
        Sample::Kept => Ok(()),
        // The frame path keeps a record that has been sampled before: its
        // last valid lighting draws the object while the sample retries,
        // rather than the object vanishing for the frames between samples.
        // A record never sampled has no lighting to keep (and the guest's
        // own setup, without records, is refused as the guest's body owns
        // the sample).
        Sample::Due { .. } if m.records().is_some() && m.u8(at(entry, 2)?)? != 0 => Ok(()),
        Sample::Due { period } => Err(Refusal::Lighting(LightingRefusal::SampleDue {
            object: handle,
            record: entry,
            last: m.u32(at(entry, 8)?)?,
            frame,
            sampled: m.u8(at(entry, 2)?)?,
            lit: m.u8(at(entry, 3)?)?,
            period,
            pixels: pixels.to_bits(),
            cause,
        })),
    }
}

/// An attachment: its root's sample into its record (`+0x30`, `+0x1c`);
/// the address of the root's light it copies.
fn child_sample(m: &mut Staged<'_>, handle: u32, entry: u32, root: u32) -> Result<u32> {
    let root_entry = cache(m, root)?;
    let owner = m.u32(at(entry, 4)?)?;
    if owner != handle {
        return Err(Refusal::Lighting(LightingRefusal::ChildOwner {
            object: handle,
            owner,
        }));
    }
    let mut sample = [0; 0x14];
    m.read(at(root_entry, 0x1c)?, &mut sample)?;
    m.write(at(entry, 0x30)?, &sample)?;
    m.write(at(entry, 0x1c)?, &sample)?;
    at(root_entry, 0x54)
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
            cause: SampleCause::NotRun,
        });
        let text = format!("{why:?}");
        assert!(
            text.contains(
                "sample due: 0xe2720003's record 0x1234500 last sampled at frame -1 (now 7"
            ),
            "{text}"
        );
        assert!(text.contains("at 0.5 pixels"), "{text}");
        assert!(
            text.contains("0x0003dfe0 did not run for it this frame"),
            "{text}"
        );
    }

    const HANDLE: u32 = 0x0001_0000;

    /// `0x0004ba21`: an object whose body `+7` bit 0 is set (the script's
    /// `object_uses_cinematic_lighting`) takes the scene block's lights
    /// (`0x003db22`: `[0x004de2f4] + 0x1c`, `0x54` bytes) into its record's
    /// `+0x54`, which is the lighting's `+0x10`. The lighting's vectors
    /// 14..17 then read the cinematic primary colour (`+0x3c`) and
    /// direction (`+0x48`) and the secondary's (`+0x54`, `+0x60`); the
    /// ambient is `+0x1c`. Nothing outside those `0x54` bytes changes.
    #[test]
    fn a_cinematic_lit_object_takes_the_scene_blocks_lights() {
        use scene_extract::layout::object_lighting::{Defaults, ShaderValues, vector_input};
        const SCENE: u32 = 0x5000;
        let mut m = FakeGuest::new();
        m.map(ENTRY, 0x100)
            .map(BODY, 0x200)
            .map(SCENE, 0x100)
            .map(0x004d_e000, 0x1000)
            .put_u32(DEFAULT_LIGHTING, SCENE)
            .put_u8(BODY + 7, 1)
            .put_u16(BODY + 0xd0, 0)
            .put_u8(ENTRY + 0xa8, 0xee);
        for k in (0..0x84).step_by(4) {
            m.put_f32(SCENE + k, k as f32);
        }
        let mut staged = Staged::new(&m);
        refresh(&mut staged, HANDLE, BODY, false, ENTRY, 5, 1.0).unwrap();
        // The record's +0x54.. is the scene's +0x1c.. for 0x54 bytes.
        for k in (0..0x54).step_by(4) {
            assert_eq!(staged.u32(ENTRY + 0x54 + k).unwrap(), ((0x1c + k) as f32).to_bits(), "+{k:#x}");
        }
        assert_eq!(staged.u8(ENTRY + 0xa8).unwrap(), 0xee, "past the copy");
        let mut words = [0u32; frame_scene::LIGHTING_WORDS];
        for (i, w) in words.iter_mut().enumerate() {
            *w = staged.u32(ENTRY + 0x44 + 4 * i as u32).unwrap();
        }
        let lighting = frame_scene::Lighting { words, root: None, functions: Default::default() };
        let defaults = Defaults { vector: [0; 3], colour: [0; 3] };
        let input = |n| vector_input(n, Some(&lighting), &defaults, ShaderValues::default()).unwrap().map(f32::from_bits);
        assert_eq!(input(15), [60.0, 64.0, 68.0], "primary colour, scene +0x3c");
        assert_eq!(input(14), [72.0, 76.0, 80.0], "primary direction, scene +0x48");
        assert_eq!(input(17), [84.0, 88.0, 92.0], "secondary colour, scene +0x54");
        assert_eq!(input(16), [96.0, 100.0, 104.0], "secondary direction, scene +0x60");
        assert_eq!(lighting.vector(0x10).map(f32::from_bits), [28.0, 32.0, 36.0], "ambient, scene +0x1c");
    }

    /// The published records of one object of `class`, holding `light`
    /// and `pass`.
    fn published(class: LightClass, light: Option<SourceLight>, pass: Option<LightPass>) -> frame_scene::ObjectRecords {
        frame_scene::ObjectRecords::new(
            frame_scene::ViewRecord::default(),
            vec![frame_scene::ObjectRecord {
                handle: HANDLE,
                parent: NONE,
                class,
                cache: None,
                extra_resident: Some(false),
                pass,
                light,
                functions: Default::default(),
            }],
        )
    }

    /// The record and the definition only: no scene lighting, structure or
    /// body flags in the arena.
    fn record_only() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(ENTRY, 0x100).map(BODY, 0x200);
        m
    }

    #[test]
    fn an_attachment_inherits_the_walks_root_without_a_pool_lookup() {
        use super::super::cache_store::{RECORD, Records};
        const ROOT: u32 = 0x0002_0001;
        let mut m = record_only();
        m.put_u32(ENTRY + 4, HANDLE);
        let records = published(LightClass::Child { root: ROOT }, None, None);
        let mut staged = Staged::new(&m).holding(Records::new(&records));
        let mut root = Box::new([0; RECORD as usize]);
        root[0x1c..0x30].fill(0x5a);
        root[0x54..0xa8].fill(0xbc);
        staged.records_mut().unwrap().insert(ROOT, root).unwrap();
        refresh(&mut staged, HANDLE, BODY, false, ENTRY, 5, 1.0).unwrap();
        assert_eq!(staged.bytes(ENTRY + 0x1c, 0x28).unwrap(), [0x5a; 0x28]);
        assert_eq!(staged.bytes(ENTRY + 0x54, 0x54).unwrap(), [0xbc; 0x54]);
        let other = ROOT + 0x10000;
        assert_eq!(
            child_sample(&mut staged, HANDLE, ENTRY, other),
            Err(Refusal::Lighting(LightingRefusal::Unpublished { object: other }))
        );
    }

    #[test]
    fn a_body_without_colour_slots_keeps_its_empty_sample_without_a_write() {
        let m = record_only();
        let records = published(LightClass::Own, None, Some(LightPass::Refreshed));
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        refresh(&mut staged, HANDLE, BODY, false, ENTRY, 40, 200.0).unwrap();
        assert!(staged.finish().writes.is_empty());
    }

    #[test]
    fn a_reused_sample_with_empty_colour_slots_takes_the_current_static_colours_once() {
        let mut m = fixture(30, 1, 1, 0);
        m.put_u16(BODY + 0x124, 2 * 24)
            .put_u16(BODY + 0x126, 0x140)
            .put_f32(0x0045_dc38, 255.0)
            .put_f32(BODY + 0x140 + 24, 1.0)
            .put_f32(BODY + 0x140 + 28, 1.0)
            .put_f32(BODY + 0x140 + 44, 1.0);
        let records = published(LightClass::Own, None, Some(LightPass::Refreshed));
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        let mut sample = Box::new([0; super::super::cache_store::RECORD as usize]);
        sample[3] = 1;
        sample[4..8].copy_from_slice(&HANDLE.to_le_bytes());
        sample[0x54] = 0xab;
        let entry = staged.records_mut().unwrap().insert(HANDLE, sample).unwrap();
        assert_eq!(cache(&mut staged, HANDLE).unwrap(), entry);
        refresh(&mut staged, HANDLE, BODY, false, entry, 40, 200.0).unwrap();
        assert_eq!(staged.u8(entry + 0xb8).unwrap(), 2);
        assert_eq!(staged.u32(entry + 0xa8).unwrap(), 0xffff00);
        assert_eq!(staged.u32(entry + 0xac).unwrap(), 0x0000ff);
        assert_eq!(staged.u8(entry + 0x54).unwrap(), 0xab);
        staged.set_u32(entry + 0xa8, 0x123456).unwrap();
        refresh(&mut staged, HANDLE, BODY, false, entry, 41, 200.0).unwrap();
        assert_eq!(staged.u32(entry + 0xa8).unwrap(), 0x123456);
    }

    /// The frame path copies the light the sim published with a scene- or
    /// structure-lit object into the record's `+0x54`, and reads neither
    /// the scene lighting nor the active structure.
    #[test]
    fn the_frame_paths_refresh_copies_the_published_light() {
        let m = record_only();
        let mut light = [0u8; frame_scene::LIGHT_BYTES];
        for (i, b) in light.iter_mut().enumerate() {
            *b = i as u8 + 1;
        }
        for class in [LightClass::Scene, LightClass::Structure(2)] {
            let records = published(class, Some(SourceLight::Light(light)), None);
            let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
            refresh(&mut staged, HANDLE, BODY, false, ENTRY, 5, 1.0).unwrap();
            assert_eq!(staged.bytes(ENTRY + 0x54, 0x54).unwrap(), light.to_vec(), "{class:?}");
        }
    }

    #[test]
    fn the_frame_paths_refresh_names_a_published_light_out_of_range() {
        let m = record_only();
        let records = published(LightClass::Structure(4), Some(SourceLight::OutOfRange { index: 4, count: 4 }), None);
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        assert_eq!(
            refresh(&mut staged, HANDLE, BODY, false, ENTRY, 5, 1.0),
            Err(Refusal::Lighting(LightingRefusal::BspLight { object: HANDLE, index: 4, count: 4 }))
        );
    }

    /// A root the lighting step refreshed, by its published answer, takes
    /// nothing more; one it did not reach is due by its record's stamps,
    /// with the published cause. No process-wide pass is read.
    #[test]
    fn the_frame_paths_refresh_takes_the_published_pass() {
        let m = fixture(NONE, 0, 0, 0);
        let records = published(LightClass::Own, None, Some(LightPass::Refreshed));
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        assert_eq!(refresh(&mut staged, HANDLE, BODY, false, ENTRY, 40, 200.0), Ok(()));
        let records = published(LightClass::Own, None, Some(LightPass::NoStore));
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        let Err(Refusal::Lighting(LightingRefusal::SampleDue { cause, period, .. })) =
            refresh(&mut staged, HANDLE, BODY, false, ENTRY, 40, 200.0)
        else {
            panic!("a root the step did not refresh is due");
        };
        assert!(cause == SampleCause::Store && period == 3);
    }

    /// A root the lighting step did not reach keeps the last valid
    /// lighting of a record sampled before (the object draws while the
    /// sample retries); a record never sampled is still refused.
    #[test]
    fn the_frame_paths_refresh_keeps_a_sampled_records_lighting_while_due() {
        let m = fixture(30, 1, 0, 0);
        let records = published(LightClass::Own, None, Some(LightPass::NoStore));
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        assert_eq!(light_sample(&m, ENTRY, BODY, 40, 200.0), Ok(Sample::Due { period: 3 }));
        assert_eq!(refresh(&mut staged, HANDLE, BODY, false, ENTRY, 40, 200.0), Ok(()));
        let m = fixture(NONE, 0, 0, 0);
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        assert!(matches!(
            refresh(&mut staged, HANDLE, BODY, false, ENTRY, 40, 200.0),
            Err(Refusal::Lighting(LightingRefusal::SampleDue { .. }))
        ));
    }

    #[test]
    fn the_frame_paths_refresh_refuses_an_unpublished_object() {
        let m = record_only();
        let records = published(LightClass::Scene, None, None);
        let mut staged = Staged::new(&m).holding(super::super::cache_store::Records::new(&records));
        assert_eq!(
            refresh(&mut staged, HANDLE + 1, BODY, false, ENTRY, 5, 1.0),
            Err(Refusal::Lighting(LightingRefusal::Unpublished { object: HANDLE + 1 }))
        );
        // Published without its light (the source did not read).
        assert_eq!(refresh(&mut staged, HANDLE, BODY, false, ENTRY, 5, 1.0), Err(Refusal::Memory));
    }
}
