//! Object lighting cache lookup, the frame's light samples and the render
//! setup's lighting copies.

use super::staged::Staged;
use super::*;
use engine::light_constants::{Error, Fpu};
use engine::render::object_lighting;
use std::sync::Mutex;

const LIGHTING_CACHE: u32 = 0x0050_9434;
const DEFAULT_LIGHTING: u32 = 0x004d_e2f4;
const ACTIVE_BSP: u32 = 0x004e_0348;
/// The view being drawn (`0x004ba050`) and the lighting record's saved
/// palette (`+0x4c`), its frame token (`+0x50`) and per-view LOD bytes
/// (`+0xbc`), as the setup's palette reuse reads them.
const VIEW_INDEX: u32 = 0x004b_a050;
const PALETTE: u32 = 0x4c;
const PALETTE_TOKEN: u32 = 0x50;
const VIEW_LOD: u32 = 0xbc;
/// A view's LOD byte that is unset.
const LOD_ABSENT: u8 = u8::MAX;
/// The lighting record's last-used frame, which `0x0004bac2` stamps.
const LAST_USED: u32 = 0xc;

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
                let cause = match pass_result(frame, handle) {
                    Some(Ok(())) => return Ok(()),
                    Some(Err(cause)) => cause,
                    None => SampleCause::NotRun,
                };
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
                        cause,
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

/// The frame's pass: which roots `0x0003dfe0` refreshed on `frame`, and
/// why it stopped for the others.
struct Pass {
    frame: u32,
    roots: Vec<(u32, std::result::Result<(), SampleCause>)>,
}

static PASS: Mutex<Pass> = Mutex::new(Pass {
    frame: NONE,
    roots: Vec::new(),
});

fn pass_result(frame: u32, handle: u32) -> Option<std::result::Result<(), SampleCause>> {
    let pass = PASS.lock().unwrap_or_else(|e| e.into_inner());
    if pass.frame != frame {
        return None;
    }
    pass.roots
        .iter()
        .rev()
        .find(|(h, _)| *h == handle)
        .map(|(_, r)| *r)
}

pub(super) fn record_pass(frame: u32, handle: u32, result: std::result::Result<(), SampleCause>) {
    let mut pass = PASS.lock().unwrap_or_else(|e| e.into_inner());
    if pass.frame != frame {
        pass.frame = frame;
        pass.roots.clear();
    }
    pass.roots.push((handle, result));
}

/// Where the pass's `0x0003dfe0` frame sits below the caller's ESP: past
/// the scratch the one_frame entry uses there (`stack - 80` and up).
pub const SAMPLE_FRAME_DEPTH: u32 = 0x100;

/// The light samples of one view's setup, before `frame_models`: for each
/// handle the setup draws (not suppressed, opacity above 0 at the reach
/// distance, as `model_records` fades it) that is a
/// root lit by its own record (body `+7` bit 0 clear, no BSP light
/// `+0xd0`), its record (`0x0003ddd0`) and `0x0003dfe0` over it, as
/// `0x0003db00` makes them at `0x0003db67` and `0x0003db98`, with the
/// pixels the setup gives it. The call's frame is at `esp` (its return
/// address there); the centre sample's rays run entry J under `cpu`'s
/// float state. A root the port stops on is left for the setup, whose
/// `SampleDue` names the cause; a handle that does not read is an error.
pub fn sample_roots(
    g: &mut Guest,
    cpu: &CpuAbi,
    handles: &[u32],
    esp: u32,
) -> std::result::Result<(), String> {
    let reach = frame_types::draw_reach::objects();
    let (frame, roots, drawn) = sample_targets(&*g, handles, reach).map_err(|why| format!("{why:?}"))?;
    run_samples(g, cpu, esp, frame, roots)?;
    // 0x0004bac2: once the setup has drawn an object, its record's last-used
    // frame is this frame, which the next frame's refresh reads (+0xc: a
    // record used the frame before blends, an older one copies).
    for handle in drawn {
        stamp_used(&mut *g, handle, frame).map_err(|why| format!("{why:?}"))?;
    }
    Ok(())
}

/// The roots' samples (`0x0003dfe0` over each root's record), as
/// [`sample_roots`] and [`sample_first_person`] make them.
fn run_samples(
    g: &mut Guest,
    cpu: &CpuAbi,
    esp: u32,
    frame: u32,
    roots: Vec<(u32, f32)>,
) -> std::result::Result<(), String> {
    use engine::render::object_lighting::refresh;
    use engine::sim_lightmap::{self as lightmap, Gap, Store, object};
    let fpu = Fpu {
        mxcsr: cpu.mxcsr,
        x87_control: cpu.x87.control,
    };
    let view = g.i32(VIEW_INDEX).map_err(|f| format!("{f:?}"))?;
    let store = if roots.is_empty() {
        None
    } else {
        match lightmap::ensure(g) {
            Ok(store) => Some(store),
            Err(Gap::NoStructure) => Some(std::sync::Arc::new(Store::empty())),
            Err(_) => None,
        }
    };
    for (handle, pixels) in roots {
        // 0x0004b7ae..0x0004b7c3: a root whose palette the setup reuses
        // this frame never reaches 0x0003db00, so its record is not
        // refreshed.
        let reused = own_record(&*g, handle)
            .and_then(|own| own.map_or(Ok(false), |entry| palette_reused(&*g, entry, frame, view)))
            .map_err(|why| format!("{why:?}"))?;
        if reused {
            record_pass(frame, handle, Ok(()));
            continue;
        }
        let Some(store) = store.as_ref() else {
            record_pass(frame, handle, Err(SampleCause::Store));
            continue;
        };
        let record = match object_lighting::record(&mut *g, handle, fpu) {
            Ok(NONE) => continue,
            Ok(record) => record,
            Err(e) => {
                record_pass(frame, handle, Err(SampleCause::Port(e)));
                continue;
            }
        };
        let c = *cpu;
        let j = |g: &mut Guest, esp| object::collide(&c, g, esp);
        let mut r = object::Run::new(&mut *g, store, fpu, j);
        let args = [record, handle];
        let done = object::push_args(&mut r, esp, refresh::RETURN, &args)
            .map_err(|f| {
                Error::Memory(MemFault {
                    addr: f.addr,
                    len: f.len as u32,
                    write: true,
                })
            })
            .and_then(|()| refresh::refresh(&mut r, esp, args, pixels.to_bits()));
        record_pass(frame, handle, done.map(|_| ()).map_err(SampleCause::Port));
    }
    Ok(())
}

/// The pixel size a first-person sample is taken at: past every period
/// threshold, so the arms and weapon take the shortest period.
const FIRST_PERSON_PIXELS: f32 = 1.0e6;

/// The roots the first person's arms and weapon are lit by: each lighting
/// owner of the pose gather's rows and the owner itself, taken to its
/// root, that is lit by its own record. The first person's owner is hidden
/// from its own view, so the view's visible objects never name it
/// ([`sample_targets`] skips what is suppressed); without this its record
/// is never sampled and the weapon, which copies its root's sample, is lit
/// by nothing.
fn first_person_targets(m: &dyn GuestMemory) -> Result<(u32, Vec<(u32, f32)>)> {
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let owner = m.u32(sections::FIRST_PERSON_OWNER)?;
    let count = (m.u16(sections::FIRST_PERSON_COUNT)? as i16).max(0) as u32;
    let mut handles = vec![owner];
    for i in 0..count.min(sections::MODEL_LIMIT) {
        handles.push(m.u32(at(
            sections::FIRST_PERSON_MODELS,
            i * sections::FIRST_PERSON_STRIDE + 4,
        )?)?);
    }
    let mut roots: Vec<(u32, f32)> = Vec::new();
    for handle in handles.into_iter().filter(|h| *h != NONE) {
        let root = lights::root_owner(m, handle)?;
        let body = objects.body(m, root)?;
        if m.u8(at(body, 7)?)? & 1 != 0
            || m.u16(at(body, 0xd0)?)? != u16::MAX
            || roots.iter().any(|(h, _)| *h == root)
        {
            continue;
        }
        roots.push((root, FIRST_PERSON_PIXELS));
    }
    Ok((m.u32(FRAME)?, roots))
}

/// The light samples of the first person's lighting roots, before its
/// setup ([`first_person_targets`]); the frame at `esp` as for
/// [`sample_roots`]. Nothing to sample is not an error.
pub fn sample_first_person(g: &mut Guest, cpu: &CpuAbi, esp: u32) -> std::result::Result<(), String> {
    let (frame, roots) = first_person_targets(&*g).map_err(|why| format!("{why:?}"))?;
    run_samples(g, cpu, esp, frame, roots)
}

/// The lighting record the object's body names (`+0xcc`) when that record
/// names the object back (`0x0004ba96..0x0004bab8`); none is made here.
fn own_record(m: &dyn GuestMemory, handle: u32) -> Result<Option<u32>> {
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let named = m.u32(at(objects.body(m, handle)?, 0xcc)?)?;
    if named == NONE {
        return Ok(None);
    }
    let pool = Pool::read(m, ptr(m, LIGHTING_CACHE)?, 0x100)?;
    let entry = at(pool.data, (named & 0xffff) * pool.stride)?;
    Ok((m.u32(at(entry, 4)?)? == handle).then_some(entry))
}

/// The setup reuses the record's saved palette this frame
/// (`0x0004b7ae`; `sections::prepare_model`'s `reusable`): its view's LOD
/// is set, a palette is saved and its token is this frame's and view's.
/// The setup stores that token only for a palette of the object's initial,
/// unvaried LOD, so the pass does not repeat that test.
fn palette_reused(m: &dyn GuestMemory, entry: u32, frame: u32, view: i32) -> Result<bool> {
    if !(0..4).contains(&view) {
        return Ok(false);
    }
    let token = frame & 0x3fff_ffff | (view as u32) << 30;
    Ok(m.u8(at(entry, VIEW_LOD + view as u32)?)? != LOD_ABSENT
        && m.u32(at(entry, PALETTE)?)? != NONE
        && m.u32(at(entry, PALETTE_TOKEN)?)? == token)
}

/// `0x0004bab2..0x0004bac2`: the record's last-used frame is `frame`, when
/// it names the object.
fn stamp_used(m: &mut dyn GuestMemory, handle: u32, frame: u32) -> Result<()> {
    if let Some(entry) = own_record(&*m, handle)? {
        m.set_u32(at(entry, LAST_USED)?, frame)?;
    }
    Ok(())
}

/// The render frame, the roots [`sample_roots`] refreshes with each one's
/// pixels, and every handle the setup draws, its fades taken at the
/// distance over `reach` (LOD Distance's, `draw_reach::objects`).
pub(super) fn sample_targets(
    m: &dyn GuestMemory,
    handles: &[u32],
    reach: f32,
) -> Result<(u32, Vec<(u32, f32)>, Vec<u32>)> {
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let tags = ptr(m, TAGS)?;
    let mut roots = Vec::new();
    let mut drawn = Vec::new();
    for &handle in handles {
        let body = objects.body(m, handle)?;
        if sections::suppressed(m, objects, handle)? {
            continue;
        }
        let (_, radius, pixels, distance) = projected(m, SceneView::Guest, body)?;
        // The setup that draws it (`model_records`) fades it at the reach
        // distance: one it draws past retail's disappear distance is
        // sampled and stamped too, or its refresh finds the sample due
        // and it is not drawn (`LightingRefusal::SampleDue`).
        if lod_bytes(m, SceneView::Guest, tags, handle, body, reach_distance(distance, reach), radius)?.0 == 0 {
            continue;
        }
        drawn.push(handle);
        if lights::root_owner(m, handle)? != handle
            || m.u8(at(body, 7)?)? & 1 != 0
            || m.u16(at(body, 0xd0)?)? != u16::MAX
            || roots.iter().any(|(h, _)| *h == handle)
        {
            continue;
        }
        roots.push((handle, pixels));
    }
    Ok((m.u32(FRAME)?, roots, drawn))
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
    const OBJECT_HEADER: u32 = 0x3000;
    const OBJECT_DATA: u32 = 0x3100;
    const CACHE_HEADER: u32 = 0x3200;
    const RECORDS: u32 = 0x4000;
    const SLOT_BODY: u32 = 0x3300;

    /// One live object whose body names the record at index 0, whose owner
    /// is `owner`.
    fn world(owner: u32) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(OBJECTS, 4)
            .map(LIGHTING_CACHE, 4)
            .map(OBJECT_HEADER, 0x100)
            .map(OBJECT_DATA, 0x20)
            .map(CACHE_HEADER, 0x100)
            .map(RECORDS, 0x200)
            .map(SLOT_BODY, 0x200)
            .put_u32(OBJECTS, OBJECT_HEADER)
            .put_u32(OBJECT_HEADER + 0x38, 1)
            .put_u32(OBJECT_HEADER + 0x24, 12)
            .put_u32(OBJECT_HEADER + 0x44, OBJECT_DATA)
            .put_u16(OBJECT_DATA, 1)
            .put_u32(OBJECT_DATA + 8, SLOT_BODY)
            .put_u32(SLOT_BODY + 0xcc, HANDLE)
            .put_u32(LIGHTING_CACHE, CACHE_HEADER)
            .put_u32(CACHE_HEADER + 0x38, 1)
            .put_u32(CACHE_HEADER + 0x24, 0x100)
            .put_u32(CACHE_HEADER + 0x44, RECORDS)
            .put_u32(RECORDS + 4, owner)
            .put_u32(RECORDS + LAST_USED, NONE);
        m
    }

    /// The first person's owner is hidden from its own view, so the lighting
    /// roots of its arms and weapon are read from the pose gather's rows and
    /// the owner, not the view's visible objects.
    #[test]
    fn the_first_persons_lighting_root_is_sampled_though_its_view_hides_it() {
        let mut m = world(HANDLE);
        m.map(sections::FIRST_PERSON_OWNER, 0x20)
            .map(FRAME, 4)
            .put_u32(FRAME, 9)
            .put_u32(SLOT_BODY + 0x14, NONE)
            .put_u16(SLOT_BODY + 0xd0, u16::MAX)
            .put_u32(sections::FIRST_PERSON_OWNER, HANDLE)
            .put_u16(sections::FIRST_PERSON_COUNT, 0);
        let want = Ok((9, vec![(HANDLE, FIRST_PERSON_PIXELS)]));
        assert_eq!(first_person_targets(&m), want);
        // A row's owner names it too, once, with the owner unset.
        m.put_u32(sections::FIRST_PERSON_OWNER, NONE)
            .put_u16(sections::FIRST_PERSON_COUNT, 1)
            .put_u32(sections::FIRST_PERSON_MODELS + 4, HANDLE);
        assert_eq!(first_person_targets(&m), want);
        // A root lit by a BSP light is not sampled (the setup copies it).
        m.put_u16(SLOT_BODY + 0xd0, 0);
        assert_eq!(first_person_targets(&m), Ok((9, vec![])));
        // No first person: nothing.
        m.put_u16(sections::FIRST_PERSON_COUNT, 0);
        assert_eq!(first_person_targets(&m), Ok((9, vec![])));
    }

    /// `0x0004bac2`: a drawn object's own record is stamped with the
    /// frame, so the next frame's `0x0003dfe0` finds it used the frame
    /// before and blends.
    #[test]
    fn a_drawn_object_stamps_its_records_last_used_frame() {
        let mut m = world(HANDLE);
        stamp_used(&mut m, HANDLE, 77).unwrap();
        assert_eq!(m.u32(RECORDS + LAST_USED).unwrap(), 77);
    }

    /// `0x0004baba`: a record that names another owner is left alone,
    /// and an object with no record (`+0xcc` -1) gets none.
    #[test]
    fn a_record_of_another_owner_or_none_is_not_stamped() {
        let mut m = world(0x0002_0000);
        stamp_used(&mut m, HANDLE, 77).unwrap();
        assert_eq!(m.u32(RECORDS + LAST_USED).unwrap(), NONE);
        let mut m = world(HANDLE);
        m.put_u32(SLOT_BODY + 0xcc, NONE);
        stamp_used(&mut m, HANDLE, 77).unwrap();
        assert_eq!(m.u32(RECORDS + LAST_USED).unwrap(), NONE);
        assert_eq!(own_record(&m, HANDLE), Ok(None));
    }

    /// `0x0004b7ae` and `0x0004ba21`: a palette saved this frame for this
    /// view is reused, so the setup does not refresh the record.
    #[test]
    fn a_palette_saved_this_frame_for_this_view_is_reused() {
        let frame = 0x8000_0123;
        let token = |view: u32| frame & 0x3fff_ffff | view << 30;
        let mut m = world(HANDLE);
        m.put_u32(RECORDS + PALETTE, 0x40)
            .put_u32(RECORDS + PALETTE_TOKEN, token(2))
            .put_u8(RECORDS + VIEW_LOD + 2, 1);
        assert_eq!(palette_reused(&m, RECORDS, frame, 2), Ok(true));
        assert_eq!(
            palette_reused(&m, RECORDS, frame, 1),
            Ok(false),
            "another view"
        );
        assert_eq!(
            palette_reused(&m, RECORDS, frame + 1, 2),
            Ok(false),
            "another frame"
        );
        assert_eq!(palette_reused(&m, RECORDS, frame, -1), Ok(false), "no view");
        m.put_u32(RECORDS + PALETTE, NONE);
        assert_eq!(
            palette_reused(&m, RECORDS, frame, 2),
            Ok(false),
            "no palette"
        );
        m.put_u32(RECORDS + PALETTE, 0x40)
            .put_u8(RECORDS + VIEW_LOD + 2, LOD_ABSENT);
        assert_eq!(palette_reused(&m, RECORDS, frame, 2), Ok(false), "no LOD");
    }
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
        let definition = BODY + 0x100;
        let mut staged = Staged::new(&m);
        refresh(&mut staged, HANDLE, BODY, definition, ENTRY, 5, 1.0).unwrap();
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
}
