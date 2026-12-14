//! The view's lighting step on the game thread, before the setup:
//! `0x0003dfe0` over each drawn root's record and the first person's
//! (`sample_roots`, `sample_first_person`), and the last-used stamp
//! `0x0004bac2`. It runs on the runtime's guest and writes the sim's
//! lighting cache, as retail's setup does; the frame path's setup then
//! reads the records the sim publishes after it
//! (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
//! render thread").

use super::*;
use engine::light_constants::{Error, Fpu};
use engine::render::object_lighting;
use frame_scene::{LightPass, PassStop};
use std::sync::Mutex;

const LIGHTING_CACHE: u32 = 0x0050_9434;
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

/// The frame's pass: which roots `0x0003dfe0` refreshed on `frame`, and
/// why it stopped for the others. The game thread's own setup call reads
/// it here; the frame path reads each root's answer from its published
/// record (`ObjectRecord::pass`, [`published`]).
struct Pass {
    frame: u32,
    roots: Vec<(u32, LightPass)>,
}

static PASS: Mutex<Pass> = Mutex::new(Pass {
    frame: NONE,
    roots: Vec::new(),
});

pub(super) fn pass_result(frame: u32, handle: u32) -> Option<LightPass> {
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

/// What the pass did with `handle` on `frame`, as the sim publishes it
/// with the root's record: [`LightPass::NotRun`] when it did not reach it.
pub(super) fn published(frame: u32, handle: u32) -> LightPass {
    pass_result(frame, handle).unwrap_or(LightPass::NotRun)
}

/// The port's stop as the record publishes it.
pub(super) fn stop_of(e: Error) -> PassStop {
    match e {
        Error::Memory(fault) => PassStop::Memory { addr: fault.addr },
        Error::Simd => PassStop::Simd,
        Error::X87(code) => PassStop::X87(code),
        Error::Divide => PassStop::Divide,
        Error::Unbounded => PassStop::Unbounded,
        Error::Data => PassStop::Data,
        Error::BoundTexture => PassStop::BoundTexture,
    }
}

pub(super) fn record_pass(frame: u32, handle: u32, result: LightPass) {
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

/// Where the light the render's samples read last changed
/// (`engine::sim_lightmap::bundle::Epoch`): our bundle installed or
/// removed, or the Lightmaps row moved between Retail and Rebaked.
static EPOCH: Mutex<engine::sim_lightmap::bundle::Epoch> =
    Mutex::new(engine::sim_lightmap::bundle::Epoch::new());

/// The roots' samples (`0x0003dfe0` over each root's record), as
/// [`sample_roots`] and [`sample_first_person`] make them. A record
/// sampled before the light its sample reads last changed is sampled
/// again (`refresh::forget_before`): a still object keeps its sample, so
/// otherwise it would keep the retail page's light under Rebaked, or the
/// bundle's under Retail, until it moved.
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
    let epoch = EPOCH
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .observe(lightmap::bundle::state(), frame);
    let asked = engine::render::ground_light::pending();
    let store = if roots.is_empty() && !asked {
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
            record_pass(frame, handle, LightPass::Refreshed);
            continue;
        }
        let Some(store) = store.as_ref() else {
            record_pass(frame, handle, LightPass::NoStore);
            continue;
        };
        let record = match object_lighting::record(&mut *g, handle, fpu) {
            Ok(NONE) => continue,
            Ok(record) => record,
            Err(e) => {
                record_pass(frame, handle, LightPass::Stopped(stop_of(e)));
                continue;
            }
        };
        if let Some(epoch) = epoch
            && let Err(e) = refresh::forget_before(&mut *g, record, epoch)
        {
            record_pass(frame, handle, LightPass::Stopped(stop_of(e)));
            continue;
        }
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
        let pass = match done {
            Ok(_) => LightPass::Refreshed,
            Err(e) => LightPass::Stopped(stop_of(e)),
        };
        record_pass(frame, handle, pass);
    }
    if asked && let Some(store) = store.as_ref() {
        ground_points(g, cpu, esp, fpu, store);
    }
    Ok(())
}

/// Points sampled a call of [`run_samples`]: a ray each, as a root's
/// sample is.
const GROUND_POINTS: usize = 16;

/// The level's light under the points the game asked about
/// (`engine::render::ground_light`: the ground of the live terrain
/// patches): the object sample's ray from each
/// (`engine::sim_lightmap::object::point`), its frame below `esp` as a
/// root's is, reading the light the render's samples read. A point the
/// port stops on is answered as one with no light.
fn ground_points(
    g: &mut Guest,
    cpu: &CpuAbi,
    esp: u32,
    fpu: Fpu,
    store: &std::sync::Arc<engine::sim_lightmap::Store>,
) {
    use engine::render::ground_light::{self, GroundSample};
    use engine::sim_lightmap::{bundle, object};
    let _render = bundle::render_scope();
    for at in ground_light::take(GROUND_POINTS) {
        let c = *cpu;
        let j = |g: &mut Guest, esp| object::collide(&c, g, esp);
        let mut r = object::Run::new(&mut *g, store, fpu, j);
        let sample = object::point(&mut r, esp, at).ok().flatten().map(GroundSample::of_words);
        ground_light::answer(at, sample);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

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
}
