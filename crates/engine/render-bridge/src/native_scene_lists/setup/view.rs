//! The view globals the setup reads, and the records the sim publishes for
//! object extraction once a view's lighting step has run
//! (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
//! render thread").
//!
//! [`publish`] runs on the game thread right after the lighting step
//! (`one_frame::game::sample_lighting`) and takes the view's globals
//! ([`frame_scene::ViewRecord`]) and each visible object's and
//! attachment's lighting class and cache record
//! ([`frame_scene::ObjectRecord`]) by value. The frame step's extraction
//! (`frame_models`) reads the view's globals from the record
//! ([`SceneView::Record`]), never from the arena; the guest's own setup
//! call and the display views read them where the guest keeps them
//! ([`SceneView::Guest`]).

use super::*;
use frame_scene::object_state::{
    CacheRecord, CamoShader, LIGHT_BYTES, LightClass, ObjectConstants, ObjectRecord as PublishedObject,
    ObjectRecords, RECORD_LIGHTING_BYTES, SAMPLE_BYTES, SourceLight, ViewProjection, ViewRecord,
};

const VIEW_INDEX: u32 = 0x004b_a050;
const LIGHTING_CACHE: u32 = 0x0050_9434;
/// The scene lighting block (`[0x004de2f4]`, its light at `+0x1c`) and the
/// active structure (`[0x004e0348]`: light count `+0x22c`, lights `+0x230`,
/// `0x5c` a light, its light at `+8`), the refresh's sources (`0x0003db00`).
const SCENE_LIGHTING: u32 = 0x004d_e2f4;
const ACTIVE_STRUCTURE: u32 = 0x004e_0348;
/// The lightmap placement of an object of type slot byte `+3` 6 (body
/// `+0x134`), the record writer's selector (`sections::prepare`).
const PLACEMENT: u32 = 0x134;
const PLACED_TYPE: u8 = 6;

/// The render's tier limit (`0x0002c490` writes it: 4 for the default
/// detail, 3 and 2 for the lower ones).
pub(super) const LOD_LIMIT: u32 = 0x004b_a01c;
pub(super) const LOD_FRACTION_MAX: u32 = 0x0045_dc78;
const LOD_KEEP_COARSER: u32 = 0x0044_ae88;
const LOD_KEEP_FINER: u32 = 0x0045_dc5c;
const LOCAL_LOD_SCALE: u32 = 0x0044_ae90;
const OBJECT_LOD_SCALE: u32 = 0x0045_e384;
const CAMO_GLOBALS: u32 = 0x0048_5a80;
const CAMO_SHADER: u32 = 0xd0;

/// Where a setup takes its view globals from.
#[derive(Clone, Copy)]
pub(in crate::native_scene_lists) enum SceneView<'a> {
    /// Where the guest keeps them: the guest's own setup call, the display
    /// views and the lighting step itself.
    Guest,
    /// The view's published record: the frame step's extraction. The
    /// record holds the main view's globals only.
    Record(&'a ViewRecord),
}

impl<'a> SceneView<'a> {
    pub(super) fn frame(self, m: &dyn GuestMemory) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(FRAME)?),
            Self::Record(view) => Ok(view.frame),
        }
    }

    pub(super) fn index(self, m: &dyn GuestMemory) -> Result<i32> {
        match self {
            Self::Guest => Ok(m.i32(VIEW_INDEX)?),
            Self::Record(view) => Ok(view.index),
        }
    }

    pub(super) fn first_person_owner(self, m: &dyn GuestMemory) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(sections::FIRST_PERSON_OWNER)?),
            Self::Record(view) => Ok(view.first_person_owner),
        }
    }

    pub(super) fn projection(self, m: &dyn GuestMemory) -> Result<ViewProjection> {
        match self {
            Self::Guest => projection(m),
            Self::Record(view) => Ok(view.projection),
        }
    }

    pub(super) fn force_full_lod(self, m: &dyn GuestMemory) -> Result<u8> {
        match self {
            Self::Guest => Ok(m.u8(FORCE_FULL_LOD)?),
            Self::Record(view) => Ok(view.force_full_lod),
        }
    }

    /// The render's tier limit (`0x004ba01c`).
    pub(super) fn lod_limit(self, m: &dyn GuestMemory) -> Result<i32> {
        match self {
            Self::Guest => Ok(m.i32(LOD_LIMIT)?),
            Self::Record(view) => Ok(view.lod_limit),
        }
    }

    pub(super) fn camo_shader(self, m: &dyn GuestMemory) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(at(ptr(m, CAMO_GLOBALS)?, CAMO_SHADER)?)?),
            Self::Record(view) => match view.camo_shader {
                CamoShader::Datum(shader) => Ok(shader),
                CamoShader::InvalidPointer => Err(Refusal::Layout),
                CamoShader::Unreadable => Err(Refusal::Memory),
            },
        }
    }

    /// Keep the guest setup's reads lazy. The frame path never retries a
    /// failed publication against a later frame's memory.
    pub(in crate::native_scene_lists) fn constant<T>(
        self, published: impl FnOnce(&ObjectConstants) -> Option<T>,
        read: impl FnOnce() -> Result<T, MemFault>,
    ) -> Result<T> {
        match self {
            Self::Guest => Ok(read()?),
            Self::Record(view) => published(&view.constants).ok_or(Refusal::Memory),
        }
    }

    pub(super) fn projection_scales(self, m: &dyn GuestMemory) -> Result<[f32; 2]> {
        self.constant(|c| c.projection, || Ok([m.f32(MIN_DEPTH)?, m.f32(SIZE_FACTOR)?]))
    }

    pub(super) fn fade(self, m: &dyn GuestMemory) -> Result<[f32; 3]> {
        self.constant(|c| c.fade, || Ok([m.f32(FADE_SPAN_SCALE)?, m.f32(FADE_MIN)?, m.f32(BYTE_SCALE)?]))
    }

    pub(in crate::native_scene_lists) fn default_distance(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.default_distance, || m.f32(DEFAULT_MODEL_DISTANCE))
    }

    pub(in crate::native_scene_lists) fn one(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.one, || m.f32(ONE))
    }

    pub(in crate::native_scene_lists) fn rect_projection(self, m: &dyn GuestMemory) -> Result<[f32; 3]> {
        self.constant(|c| c.rect_projection, || Ok([
            m.f32(0x0045_dbbc)?, m.f32(0x0045_dbcc)?, m.f32(0x0045_dc7c)?,
        ]))
    }

    pub(super) fn epsilon(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.epsilon, || m.f32(DISTANCE_EPSILON))
    }

    pub(super) fn camo_alpha(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.camo_alpha, || m.f32(0x0045_e0dc))
    }

    pub(super) fn local_scale(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.local_scale, || m.f32(LOCAL_LOD_SCALE))
    }

    pub(super) fn object_scale(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.object_scale, || m.f32(OBJECT_LOD_SCALE))
    }

    pub(super) fn default_cuts(self, m: &dyn GuestMemory) -> Result<[f32; 5]> {
        self.constant(|c| c.default_cuts, || Ok([
            m.f32(0x0045_dc00)?, m.f32(0x0045_dc18)?, m.f32(0x0045_dbfc)?,
            m.f32(0x0045_dc10)?, m.f32(SIZE_FACTOR)?,
        ]))
    }

    pub(super) fn fraction_max(self, m: &dyn GuestMemory) -> Result<f32> {
        self.constant(|c| c.fraction_max, || m.f32(LOD_FRACTION_MAX))
    }

    pub(super) fn hysteresis(self, m: &dyn GuestMemory) -> Result<[f32; 2]> {
        self.constant(|c| c.hysteresis, || Ok([m.f32(LOD_KEEP_COARSER)?, m.f32(LOD_KEEP_FINER)?]))
    }

    /// The item build's view: the record's, `None` for the guest's.
    pub(super) fn items(self) -> Option<engine::render::light_gather::first_person_items::ItemView> {
        match self {
            Self::Guest => None,
            Self::Record(view) => Some(engine::render::light_gather::first_person_items::ItemView {
                screen_scale: view.items.screen_scale,
                position: view.items.position,
                forward: view.items.forward,
                camo: engine::render::light_gather::first_person_items::Camo {
                    index: view.items.camo.index,
                    off: view.items.camo.off,
                    strengths: view.items.camo.strengths,
                },
                lod: engine::render::light_gather::first_person_items::LodScales {
                    double: view.items.lod.double,
                    two: view.items.lod.two,
                    scales: view.items.lod.scales,
                },
            }),
        }
    }

    /// The record writer's camera: the record's, `None` for the guest's
    /// (the writer reads it there only when it projects a rectangle).
    pub(in crate::native_scene_lists) fn rect(self) -> Option<&'a frame_scene::RectCamera> {
        match self {
            Self::Guest => None,
            Self::Record(view) => Some(&view.rect),
        }
    }

    /// `vis`'s flags (`+0x2a60`). A record holds the main view's only.
    pub(super) fn vis_flags(self, m: &dyn GuestMemory, vis: u32) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(at(vis, VIS_FLAGS)?)?),
            Self::Record(view) if vis == MAIN_VIS => Ok(view.vis_flags),
            Self::Record(_) => Err(Refusal::Layout),
        }
    }

    pub(super) fn category(self, m: &dyn GuestMemory) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(VIEW_CATEGORY)?),
            Self::Record(view) => Ok(view.category),
        }
    }

    pub(super) fn sky(self, m: &dyn GuestMemory) -> Result<u32> {
        match self {
            Self::Guest => Ok(m.u32(VIEW_SKY_DATUM)?),
            Self::Record(view) => Ok(view.sky),
        }
    }

    pub(super) fn sky_fade_fraction(self, m: &dyn GuestMemory) -> Result<f32> {
        match self {
            Self::Guest => Ok(m.f32(SKY_FADE_FRACTION)?),
            Self::Record(view) => Ok(view.sky_fade_fraction),
        }
    }

    pub(super) fn sky_flat_ambient(self, m: &dyn GuestMemory) -> Result<u8> {
        match self {
            Self::Guest => Ok(m.u8(SKY_FLAT_AMBIENT)?),
            Self::Record(view) => Ok(view.sky_flat_ambient),
        }
    }

    /// `vis`'s eye (`+0x2a68`) and the camera's forward vector.
    pub(super) fn eye_forward(self, m: &dyn GuestMemory, vis: u32) -> Result<([f32; 3], [f32; 3])> {
        match self {
            Self::Guest => Ok((m.vec3(at(vis, VIS_CAMERA_POSITION)?)?, m.vec3(CAMERA_FORWARD)?)),
            Self::Record(view) if vis == MAIN_VIS => Ok((view.eye, view.forward)),
            Self::Record(_) => Err(Refusal::Layout),
        }
    }
}

/// The projection globals `projected` reads, where the guest keeps them.
fn projection(m: &dyn GuestMemory) -> Result<ViewProjection> {
    let [x, y, z, w] = PROJECTION_DEPTH;
    Ok(ViewProjection {
        camera: m.vec3(CAMERA)?,
        distance_scale: m.f32(CAMERA_DISTANCE_SCALE)?,
        depth_row: [m.f32(x)?, m.f32(y)?, m.f32(z)?, m.f32(w)?],
        pixel_scale: m.f32(PIXEL_SCALE)?,
        object_size_scale: m.f32(OBJECT_SIZE_SCALE)?,
    })
}

/// The render clock as the layer inputs read it.
struct Clock<'a>(&'a dyn GuestMemory);

impl scene_extract::GuestRead for Clock<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

/// The main view's globals as extraction reads them, now; why not when
/// they do not read.
pub fn view_record(m: &dyn GuestMemory) -> std::result::Result<ViewRecord, String> {
    read_view(m).map_err(|why| format!("{why:?}"))
}

fn read_view(m: &dyn GuestMemory) -> Result<ViewRecord> {
    let guest = SceneView::Guest;
    let (eye, forward) = guest.eye_forward(m, MAIN_VIS)?;
    Ok(ViewRecord {
        frame: m.u32(FRAME)?,
        index: m.i32(VIEW_INDEX)?,
        projection: projection(m)?,
        force_full_lod: m.u8(FORCE_FULL_LOD)?,
        lod_limit: m.i32(LOD_LIMIT)?,
        constants: ObjectConstants {
            projection: guest.projection_scales(m).ok(),
            fade: guest.fade(m).ok(),
            default_distance: guest.default_distance(m).ok(),
            one: guest.one(m).ok(),
            epsilon: guest.epsilon(m).ok(),
            camo_alpha: guest.camo_alpha(m).ok(),
            local_scale: guest.local_scale(m).ok(),
            object_scale: guest.object_scale(m).ok(),
            default_cuts: guest.default_cuts(m).ok(),
            fraction_max: guest.fraction_max(m).ok(),
            hysteresis: guest.hysteresis(m).ok(),
            pixel_quantize: m.f32(records::PIXEL_QUANTIZE).ok(),
            shade_quantize: m.f32(records::SHADE_QUANTIZE).ok(),
            rect_min: m.f32(records::RECT_MIN).ok(),
            rect_projection: guest.rect_projection(m).ok(),
            rect_tiny: m.f32(records::RECT_TINY).ok(),
        },
        camo_shader: match guest.camo_shader(m) {
            Ok(shader) => CamoShader::Datum(shader),
            Err(Refusal::Layout) => CamoShader::InvalidPointer,
            Err(_) => CamoShader::Unreadable,
        },
        rect: rect_camera(m)?,
        items: item_view(m)?,
        vis_flags: m.u32(at(MAIN_VIS, VIS_FLAGS)?)?,
        eye,
        forward,
        first_person_owner: m.u32(sections::FIRST_PERSON_OWNER)?,
        category: m.u32(VIEW_CATEGORY)?,
        sky: m.u32(VIEW_SKY_DATUM)?,
        sky_fade_fraction: m.f32(SKY_FADE_FRACTION)?,
        sky_flat_ambient: m.u8(SKY_FLAT_AMBIENT)?,
        time: scene_extract::layout::layer_inputs::render_time(&Clock(m)),
    })
}

const RECT_CAMERA: u32 = 0x004b_9da0;
const PROJECTION: u32 = 0x004b_9e14;

/// The record writer's camera where the guest keeps it, as its
/// rectangle (`records::projected_rect`) reads it.
pub(in crate::native_scene_lists) fn rect_camera(m: &dyn GuestMemory) -> Result<frame_scene::RectCamera> {
    let word = |offset: u32| -> Result<f32> { Ok(m.f32(PROJECTION + offset)?) };
    let edge = |offset: u32| -> Result<i16> { Ok(m.u16(RECT_CAMERA + offset)? as i16) };
    let mut rows = [0.0; 9];
    for (i, row) in rows.iter_mut().enumerate() {
        *row = word(4 + 4 * i as u32)?;
    }
    Ok(frame_scene::RectCamera {
        position: m.vec3(RECT_CAMERA)?,
        scale: word(0)?,
        rows,
        x_scale: word(0x78)?,
        x_bias: word(0x98)?,
        y_scale: word(0x8c)?,
        y_bias: word(0x9c)?,
        viewport: [edge(0x30)?, edge(0x32)?, edge(0x34)?, edge(0x36)?],
        full_rect: m.u8(records::FULL_RECT)?,
        empty_rect: m.u8(records::EMPTY_RECT)?,
    })
}

/// The item build's view where the guest keeps it.
fn item_view(m: &dyn GuestMemory) -> Result<frame_scene::ItemView> {
    use engine::render::light_gather::first_person_items::{
        CAMO_INDEX, CAMO_OFF, CAMO_STRENGTHS, LodScales, SCREEN_SCALE, VIEW_FORWARD, VIEW_POSITION,
    };
    let lod = LodScales::read(|at| m.u8(at).ok(), |at| m.f32(at).ok());
    Ok(frame_scene::ItemView {
        lod: frame_scene::LodScales { double: lod.double, two: lod.two, scales: lod.scales },
        screen_scale: m.f32(SCREEN_SCALE)?,
        position: m.vec3(VIEW_POSITION)?,
        forward: m.vec3(VIEW_FORWARD)?,
        camo: frame_scene::CamoState {
            index: m.u32(CAMO_INDEX)?,
            off: m.u8(CAMO_OFF)?,
            strengths: [m.f32(CAMO_STRENGTHS[0])?, m.f32(CAMO_STRENGTHS[1])?],
        },
    })
}

/// `handle`'s record: its parent, its light class as the refresh picks it
/// (`lighting::refresh`), the light the refresh copies for a scene- or
/// structure-lit object, the lighting step's answer on `frame` for a root
/// lit by its own record, and the cache record its body names when that
/// record names it back (none is made here).
fn object_record(m: &dyn GuestMemory, handle: u32, body: u32, pass: &PassOf<'_>, frame: u32) -> Result<PublishedObject> {
    let parent = m.u32(at(body, 0x14)?)?;
    let structure = m.u16(at(body, 0xd0)?)?;
    let class = if m.u8(at(body, 7)?)? & 1 != 0 {
        LightClass::Scene
    } else if structure != u16::MAX {
        LightClass::Structure(structure)
    } else {
        match lights::root_owner(m, handle)? {
            root if root == handle => LightClass::Own,
            root => LightClass::Child { root },
        }
    };
    let named = m.u32(at(body, 0xcc)?)?;
    let cache = if named == NONE {
        None
    } else {
        let pool = Pool::read(m, ptr(m, LIGHTING_CACHE)?, 0x100)?;
        let entry = at(pool.data, (named & 0xffff) * pool.stride)?;
        if m.u32(at(entry, 4)?)? == handle { Some(cache_record(m, named, entry)?) } else { None }
    };
    let pass = (class == LightClass::Own).then(|| pass(frame, handle));
    Ok(PublishedObject {
        handle,
        parent,
        class,
        cache,
        extra_resident: extra_resident(m, body),
        pass,
        light: source_light(m, class),
        functions: body_functions(m, handle, body),
    })
}

/// The light the refresh copies into the record of a scene- or
/// structure-lit object (`0x0003db00`): the scene lighting's `+0x1c`, or
/// the active structure's light at the index, `0x54` bytes. `None` for
/// any other class, or when the source does not read.
fn source_light(m: &dyn GuestMemory, class: LightClass) -> Option<SourceLight> {
    let read = |at_: u32| -> Result<SourceLight> {
        let mut light = [0u8; LIGHT_BYTES];
        m.read(at_, &mut light)?;
        Ok(SourceLight::Light(light))
    };
    let light = || -> Result<SourceLight> {
        match class {
            LightClass::Scene => read(at(ptr(m, SCENE_LIGHTING)?, 0x1c)?),
            LightClass::Structure(index) => {
                let block = ptr(m, ACTIVE_STRUCTURE)?;
                let count = m.u32(at(block, 0x22c)?)?;
                if u32::from(index) >= count {
                    return Ok(SourceLight::OutOfRange { index, count });
                }
                read(at(ptr(m, at(block, 0x230)?)?, u32::from(index) * 0x5c + 8)?)
            }
            LightClass::Own | LightClass::Child { .. } => Err(Refusal::Layout),
        }
    };
    match class {
        LightClass::Scene | LightClass::Structure(_) => light().ok(),
        LightClass::Own | LightClass::Child { .. } => None,
    }
}

/// The lightmap (`[0x004e0344]`).
const LIGHTMAP: u32 = 0x004e_0344;

/// The active structure's lightmap group where the guest keeps it, when it
/// lights the active structure (`0x0002d000`'s test: the lightmap has a
/// group, `+0x80` above 0, there is an active structure, and the group's
/// `+0x1c` is set and its `+4` is the structure's `+8`).
pub(in crate::native_scene_lists) fn active_group(m: &dyn GuestMemory) -> Result<Option<u32>> {
    let lightmap = m.u32(LIGHTMAP)?;
    if lightmap == 0 || m.i32(at(lightmap, 0x80)?)? <= 0 {
        return Ok(None);
    }
    let bsp = m.u32(ACTIVE_STRUCTURE)?;
    if bsp == 0 {
        return Ok(None);
    }
    let group = ptr(m, at(lightmap, 0x84)?)?;
    Ok((m.u32(at(group, 0x1c)?)? != NONE && m.u32(at(group, 4)?)? == m.u32(at(bsp, 8)?)?).then_some(group))
}

/// The view's lightmap group as the frame path's light class reads it
/// (`records::light_class`): whether it lights the active structure and,
/// for each of `placements` (`0x7ff` none), its row's identity and whether
/// its block is resident, as the mounted lookup answers it (a block whose
/// lookup needs the guest's queue is not resident), on a staged overlay
/// that is dropped.
pub(in crate::native_scene_lists) fn published_lightmap(
    m: &dyn GuestMemory, placements: &[u16],
) -> Result<frame_scene::StructureLightmap> {
    use records::{BLOCK_SIZE, GROUP_BLOCK_MAP, GROUP_BLOCKS, GROUP_PLACEMENTS, PLACEMENT_ROW};
    let Some(group) = active_group(m)? else {
        return Ok(frame_scene::StructureLightmap::default());
    };
    let rows = placements
        .iter()
        .filter(|&&index| u32::from(index) != 0x7ff)
        .map(|&index| {
            let placement = u32::from(index);
            let identity = (|| -> Result<u32> {
                let row = at(ptr(m, at(group, GROUP_PLACEMENTS)?)?, placement * PLACEMENT_ROW)?;
                Ok(m.u32(at(row, 8)?)?)
            })()
            .ok();
            let resident = (|| -> Result<bool> {
                let map = at(ptr(m, at(group, GROUP_BLOCK_MAP)?)?, placement * PLACEMENT_ROW)?;
                let block = u32::from(m.u16(at(map, 2)?)?);
                let block = at(ptr(m, at(group, GROUP_BLOCKS)?)?, block * BLOCK_SIZE + 0xc)?;
                match super::touch_resource(m, block) {
                    Ok((resident, _)) => Ok(resident),
                    Err(Refusal::Residency) => Ok(false),
                    Err(e) => Err(e),
                }
            })()
            .ok();
            frame_scene::Placement { index, identity, resident }
        })
        .collect();
    Ok(frame_scene::StructureLightmap::new(true, rows))
}

/// The lightmap placement the record writer takes for `handle`'s records
/// (`sections::prepare`'s selector, `& 0x7ff`): body `+0x134` for an
/// object whose type slot byte `+3` is 6, else none (`0x7ff`).
fn placement(m: &dyn GuestMemory, slot: u32, body: u32) -> Result<u16> {
    if m.u8(at(slot, 3)?)? != PLACED_TYPE {
        return Ok(0x7ff);
    }
    Ok(m.u16(at(body, PLACEMENT)?)? & 0x7ff)
}

/// `sections::prepare`'s lookup of the object's render model's extra
/// geometry resource (`0x0004bda5`..`0x0004bdb4`): whether it is resident,
/// on a staged overlay that is dropped. A lookup that needs the guest's
/// queue is not resident, as the frame path's mounted geometry takes it;
/// `None` when the tags do not read.
fn extra_resident(m: &dyn GuestMemory, body: u32) -> Option<bool> {
    let answer = || -> Result<bool> {
        let tags = ptr(m, TAGS)?;
        let hlmt = m.u32(at(tag(m, tags, m.u32(body)?)?, 0x38)?)?;
        if hlmt == NONE {
            return Ok(false);
        }
        let datum = m.u32(at(tag(m, tags, hlmt)?, 4)?)?;
        if datum == NONE {
            return Ok(false);
        }
        let model = tag(m, tags, datum)?;
        if m.i32(at(model, 0x74)?)? <= 0 {
            return Ok(false);
        }
        let resource = at(ptr(m, at(model, 0x78)?)?, 0x34)?;
        match residency::touch(&mut super::staged::Staged::new(m), resource, true) {
            Err(Refusal::Residency) => Ok(false),
            touched => touched,
        }
    };
    answer().ok()
}

fn cache_record(m: &dyn GuestMemory, handle: u32, entry: u32) -> Result<CacheRecord> {
    let mut sample = [0u8; SAMPLE_BYTES];
    m.read(at(entry, 0x1c)?, &mut sample)?;
    let mut lighting = [0u8; RECORD_LIGHTING_BYTES];
    m.read(at(entry, 0x44)?, &mut lighting)?;
    let mut lod = [0u8; 4];
    m.read(at(entry, 0xbc)?, &mut lod)?;
    let mut history = [[0u8; 16]; 4];
    for (view, bytes) in history.iter_mut().enumerate() {
        m.read(at(entry, 0xc0 + 0x10 * view as u32)?, bytes)?;
    }
    Ok(CacheRecord {
        handle,
        owner: m.u32(at(entry, 4)?)?,
        sampled_at: m.u32(at(entry, 8)?)?,
        used_at: m.u32(at(entry, 0xc)?)?,
        sampled: m.u8(at(entry, 2)?)?,
        lit: m.u8(at(entry, 3)?)?,
        sample,
        lighting,
        lod,
        history,
    })
}

/// The view's records, after its lighting step: its globals
/// ([`view_record`]) and a record for each of `handles` and each of their
/// attachments (body `+0x10`, then each child's `+0xc`). A handle that
/// does not read, or an attachment chain that loops, is an error.
pub fn publish(m: &dyn GuestMemory, handles: &[u32]) -> std::result::Result<ObjectRecords, String> {
    publish_records(m, handles).map_err(|why| format!("{why:?}"))
}

/// What the view's lighting step did with a root on a frame.
type PassOf<'a> = dyn Fn(u32, u32) -> frame_scene::LightPass + 'a;

fn publish_records(m: &dyn GuestMemory, handles: &[u32]) -> Result<ObjectRecords> {
    publish_with(m, handles, &super::light_pass::published)
}

/// [`publish_records`] with the lighting step's answers from `pass`.
fn publish_with(m: &dyn GuestMemory, handles: &[u32], pass: &PassOf<'_>) -> Result<ObjectRecords> {
    let view = read_view(m)?;
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let mut out: Vec<PublishedObject> = Vec::new();
    let mut placements = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut pending: Vec<u32> = handles.iter().rev().copied().collect();
    while let Some(handle) = pending.pop() {
        if !seen.insert(handle) {
            continue;
        }
        if out.len() > objects.end as usize {
            return Err(Refusal::Layout);
        }
        let slot = objects.slot(m, handle)?;
        let body = ptr(m, at(slot, 8)?)?;
        let record = object_record(m, handle, body, pass, view.frame)?;
        placements.push(placement(m, slot, body)?);
        // An attachment's refresh copies its root's sample and light: the
        // root's record goes with it, visible or not.
        if let LightClass::Child { root } = record.class {
            pending.push(root);
        }
        out.push(record);
        let mut child = m.u32(at(body, 0x10)?)?;
        let mut children = Vec::new();
        for _ in 0..objects.end {
            if child == NONE {
                break;
            }
            children.push(child);
            child = m.u32(at(objects.body(m, child)?, 0xc)?)?;
        }
        if child != NONE {
            return Err(Refusal::Layout);
        }
        pending.extend(children.into_iter().rev());
    }
    let lightmap = published_lightmap(m, &placements)?;
    // What the walk would ask the function evaluator and the arena's
    // animation state, answered here on the game thread from the memory
    // the rest of the records are read from.
    let walked = walked(m, objects, handles, view.first_person_owner)?;
    let (functions, poses) = publish_answers(m, objects, &out, &walked, view.camo_shader)?;
    Ok(ObjectRecords::new(view, out).with_lightmap(lightmap).with_functions(functions).with_poses(poses))
}

/// Each published object's function values and each drawn pose
/// (`publish_answers`).
type Answers = (Vec<(u32, frame_scene::ObjectFunctions)>, Vec<(u32, frame_scene::DrawnPose)>);

/// The objects the frame's walk draws from `handles`: each handle but the
/// first person's `owner` (the objects stage leaves it to the first
/// person's own walk, `viewmodels`, which evaluates its arms' and
/// weapon's values and poses itself), and each of their attachments. A
/// root published only for its attachment's light is not walked.
fn walked(m: &dyn GuestMemory, objects: Pool, handles: &[u32], owner: u32) -> Result<std::collections::HashSet<u32>> {
    let mut walked = std::collections::HashSet::new();
    let mut pending: Vec<u32> = handles.iter().copied().filter(|&h| h != owner).collect();
    while let Some(handle) = pending.pop() {
        if !walked.insert(handle) {
            continue;
        }
        if walked.len() > objects.end as usize {
            return Err(Refusal::Layout);
        }
        let mut child = m.u32(at(objects.body(m, handle)?, 0x10)?)?;
        for _ in 0..objects.end {
            if child == NONE {
                break;
            }
            pending.push(child);
            child = m.u32(at(objects.body(m, child)?, 0xc)?)?;
        }
    }
    Ok(walked)
}

/// Tags that do not read publish no answers: the walk then names each
/// value it wanted as unpublished, and draws no drawn pose. Only the
/// objects the walk draws (`walked`) take answers: the evaluator and the
/// pose build cost the game thread per object.
fn publish_answers(
    m: &dyn GuestMemory, objects: Pool, out: &[PublishedObject],
    walked: &std::collections::HashSet<u32>, camo: CamoShader,
) -> Result<Answers> {
    let Ok(tags) = ptr(m, TAGS) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let mut functions = Vec::with_capacity(walked.len());
    let mut poses = Vec::new();
    for record in out.iter().filter(|r| walked.contains(&r.handle)) {
        let body = objects.body(m, record.handle)?;
        functions.push((record.handle, super::publish_answers::functions(m, tags, record.handle, body, camo)));
        if let Some(pose) = super::publish_answers::pose(m, tags, objects, record.handle) {
            poses.push((record.handle, pose));
        }
    }
    Ok((functions, poses))
}

// Published on the game thread with the record (frame_world_ratchet: the
// publish step stays here by design).
/// The tag group a tag instance names (`+0`, the group code as a `u32`).
const WEAP: u32 = u32::from_be_bytes(*b"weap");

/// An object's function values for Halo 3 materials: a weapon's, by Halo 2's
/// names ([`frame_scene::object::WEAPON_INPUTS`]), as its own shaders would
/// read them, and every object's body and shield vitality
/// ([`frame_scene::object::BODY_VITALITY`], [`frame_scene::object::SHIELD_VITALITY`]);
/// docs/games/h3/materials.md, "Map frames", "Meters" and "Colour
/// functions". Read on the game thread, into the object's record
/// ([`frame_scene::ObjectRecord::functions`]).
pub(super) fn object_functions(m: &dyn GuestMemory, handle: u32) -> frame_scene::FunctionValues {
    // The first-person walk only has the handle. The publisher already
    // validated the slot and takes all three answers from that body.
    let body = || Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, handle);
    if let Ok(body) = body() {
        return body_functions(m, handle, body);
    }
    let mut values = frame_scene::FunctionValues::default();
    values.insert(frame_scene::object::RANDOM_GLOW, random_glow(handle));
    values
}

fn body_functions(m: &dyn GuestMemory, handle: u32, body: u32) -> frame_scene::FunctionValues {
    let mut values = frame_scene::FunctionValues::default();
    let is_weapon = || -> Option<bool> {
        let datum = m.u32(body).ok()?;
        let tags = ptr(m, TAGS).ok()?;
        Some(datum != NONE && m.u32(at(tags, (datum & 0xffff) * 16).ok()?).ok()? == WEAP)
    };
    if is_weapon() == Some(true) {
        values = super::functions::evaluate(m, handle, &frame_scene::object::WEAPON_INPUTS);
    }
    for (key, value) in vitalities(m, body).into_iter().flatten() {
        values.insert(key, value);
    }
    values.insert(frame_scene::object::RANDOM_GLOW, random_glow(handle));
    for (key, value) in unit_functions(m, body).into_iter().flatten() {
        values.insert(key, value);
    }
    values
}

/// Halo 3's `random_glow`: a value 0 to 1 each object keeps, here a hash of
/// its handle (its slot and salt), so one object holds one value for its
/// life and two objects differ.
fn random_glow(handle: u32) -> f32 {
    let h = handle.wrapping_mul(0x9e37_79b1);
    let h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    (h >> 8) as f32 / (1u32 << 24) as f32
}

/// Where a unit's body part starts (`sim_objects::unit_part::BODY_OFFSET`),
/// and the fields read from it: the driver's seat's power (seat 0 of
/// `SEAT_POWER`, `+0x130`) and the offset of the dialogue block (`+0x216`,
/// a signed distance from the body), whose line word (`+0x0c`) is positive
/// while the unit speaks a line.
const UNIT_PART: u32 = 0x12c;
const SEAT_POWER: u32 = 0x130;
const DIALOGUE_OFFSET: u32 = 0x216;
const DIALOGUE_LINE: u32 = 0x0c;
/// The body's object type byte, 0 for a biped and 1 for a vehicle, the two
/// kinds that carry a unit part.
const BODY_KIND: u32 = 0xaa;

/// A unit's function values for Halo 3 materials: `talking` (1 while its
/// dialogue block holds a line, else 0), and `driver_seat_power` and
/// `occupied_boost` (the driver's seat's power, which rises while the seat
/// is occupied and falls when it is not). Nothing for an object that is not
/// a biped or a vehicle, or a body that does not read.
fn unit_functions(m: &dyn GuestMemory, body: u32) -> Option<[(u32, f32); 3]> {
    use frame_scene::object::{DRIVER_SEAT_POWER, OCCUPIED_BOOST, TALKING};
    if m.u8(at(body, BODY_KIND).ok()?).ok()? > 1 {
        return None;
    }
    let power = f32::from_bits(m.u32(at(body, UNIT_PART + SEAT_POWER).ok()?).ok()?);
    let power = if power.is_nan() { 0.0 } else { power.clamp(0.0, 1.0) };
    let offset = i32::from(m.u16(at(body, UNIT_PART + DIALOGUE_OFFSET).ok()?).ok()? as i16);
    let talking = (|| -> Option<f32> {
        let block = body.checked_add_signed(offset).filter(|_| offset > 0)?;
        let line = m.u16(at(block, DIALOGUE_LINE).ok()?).ok()? as i16;
        Some(f32::from(line > 0))
    })()
    .unwrap_or(0.0);
    Some([(TALKING, talking), (DRIVER_SEAT_POWER, power), (OCCUPIED_BOOST, power)])
}

/// The body vitality (`+0xec`) and shield vitality (`+0xf0`) of an object's
/// body, clamped to 0 to 1 as the base import clamps them; nothing for a
/// body that does not read, and a NaN reads 0.
fn vitalities(m: &dyn GuestMemory, body: u32) -> Option<[(u32, f32); 2]> {
    let value = |offset: u32| -> Option<f32> {
        let v = f32::from_bits(m.u32(at(body, offset).ok()?).ok()?);
        Some(if v.is_nan() { 0.0 } else { v.clamp(0.0, 1.0) })
    };
    Some([(frame_scene::object::BODY_VITALITY, value(0xec)?), (frame_scene::object::SHIELD_VITALITY, value(0xf0)?)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const POOL: u32 = 0x11000;
    const SLOTS: u32 = 0x11100;
    const CACHE: u32 = 0x19000;
    const ENTRIES: u32 = CACHE + 0x100;
    const ROOT: u32 = 0x7100_0000;
    const CHILD: u32 = 0x7100_0001;
    const LAMP: u32 = 0x7100_0002;

    /// Three objects: a root lit by its own record, its attachment, and a
    /// structure-lit object with no record of its own; the main view's
    /// globals set.
    fn guest() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(0x004b_9000, 0x2000)
            .map(0x004c_1000, 0x1000)
            .map(0x0046_7000, 0x1000)
            .map(0x004e_0000, 0x1000)
            .put_u32(LOD_LIMIT, 4)
            .put_f32(0x004b_9e14 + 0x78, 320.0)
            .put_u16(CAMERA + 0x36, 640)
            .put_u8(0x0050_9411, 1)
            .put_f32(0x0046_70e4, 0.5)
            .put_f32(0x0048_5618 + 4, 6.0)
            .map(MAIN_VIS, 0x3000)
            .map(0x0048_5000, 0x1000)
            .put_u32(FRAME, 23)
            .put_u32(VIEW_INDEX, 1)
            .put_f32(CAMERA, 4.0)
            .put_f32(CAMERA_FORWARD, 1.0)
            .put_f32(CAMERA_DISTANCE_SCALE, 2.0)
            .put_f32(PROJECTION_DEPTH[3], 1.0)
            .put_f32(PIXEL_SCALE, 10.0)
            .put_f32(OBJECT_SIZE_SCALE, 1.5)
            .put_u8(FORCE_FULL_LOD, 1)
            .put_u32(MAIN_VIS + VIS_FLAGS, 0x80)
            .put_f32(MAIN_VIS + VIS_CAMERA_POSITION + 8, 3.0)
            .put_u32(sections::FIRST_PERSON_OWNER, NONE)
            .put_u32(VIEW_CATEGORY, 3)
            .put_u32(VIEW_SKY_DATUM, 0xe100_0002)
            .put_f32(SKY_FADE_FRACTION, 0.25)
            .put_u8(SKY_FLAT_AMBIENT, 1)
            .put(0x0048_58a0, &2.5f64.to_le_bytes())
            .put_u32(OBJECTS, POOL)
            .put_u32(POOL + 0x24, 12)
            .put_u32(POOL + 0x38, 3)
            .put_u32(POOL + 0x44, SLOTS)
            .put_u32(LIGHTING_CACHE, CACHE)
            .put_u32(CACHE + 0x24, 0x100)
            .put_u32(CACHE + 0x38, 2)
            .put_u32(CACHE + 0x44, ENTRIES);
        for (i, (handle, first, next, parent, structure)) in [
            (ROOT, CHILD, NONE, NONE, u16::MAX),
            (CHILD, NONE, NONE, ROOT, u16::MAX),
            (LAMP, NONE, NONE, NONE, 4),
        ]
        .into_iter()
        .enumerate()
        {
            let index = i as u32;
            let body = 0x12000 + 0x1000 * index;
            m.put_u16(SLOTS + 12 * index, (handle >> 16) as u16)
                .put_u32(SLOTS + 12 * index + 8, body)
                .put_u32(body + 0xc, next)
                .put_u32(body + 0x10, first)
                .put_u32(body + 0x14, parent)
                .put_u16(body + 0xd0, structure)
                .put_u32(body + 0xcc, if index < 2 { 0x7a00_0000 | index } else { NONE });
            if index < 2 {
                let entry = ENTRIES + 0x100 * index;
                m.put_u32(entry + 4, handle)
                    .put_u8(entry + 3, 1)
                    .put_u32(entry + 0xc, 22)
                    .put_u32(entry + 0x44, handle)
                    .put_u32(entry + 0x4c, NONE)
                    .put_u32(entry + 0xbc, 0xff02_ffff)
                    .put_u8(entry + 0xc0 + 0x10, 7);
            }
        }
        m
    }

    #[test]
    fn the_view_record_holds_the_globals_the_setup_reads() {
        let m = guest();
        let view = view_record(&m).unwrap();
        assert_eq!(view.frame, 23);
        assert_eq!(view.index, 1);
        assert_eq!(view.projection.camera, [4.0, 0.0, 0.0]);
        assert_eq!(view.projection.distance_scale, 2.0);
        assert_eq!(view.projection.depth_row, [0.0, 0.0, 0.0, 1.0]);
        assert_eq!(view.projection.pixel_scale, 10.0);
        assert_eq!(view.projection.object_size_scale, 1.5);
        assert_eq!(view.force_full_lod, 1);
        assert_eq!(view.vis_flags, 0x80);
        assert_eq!(view.eye, [0.0, 0.0, 3.0]);
        assert_eq!(view.forward, [1.0, 0.0, 0.0]);
        assert_eq!(view.first_person_owner, NONE);
        assert_eq!((view.category, view.sky, view.sky_fade_fraction, view.sky_flat_ambient), (3, 0xe100_0002, 0.25, 1));
        assert_eq!(view.time, Some(2.5));
        assert_eq!(view.lod_limit, 4);
        assert_eq!(view.rect.position, [4.0, 0.0, 0.0]);
        assert_eq!(view.rect.x_scale, 320.0);
        assert_eq!(view.rect.viewport, [0, 0, 0, 640]);
        assert_eq!((view.rect.full_rect, view.rect.empty_rect), (0, 1));
        assert_eq!(view.items.screen_scale, 0.5);
        assert_eq!(view.items.position, [0.0, 6.0, 0.0]);
    }

    /// The record answers what the guest would, and reads nothing: the
    /// same answers hold with the guest's view globals unmapped.
    #[test]
    fn a_record_view_answers_from_the_record_and_reads_no_guest() {
        let m = guest();
        let view = view_record(&m).unwrap();
        let empty = FakeGuest::new();
        let record = SceneView::Record(&view);
        assert_eq!(record.frame(&empty).unwrap(), SceneView::Guest.frame(&m).unwrap());
        assert_eq!(record.index(&empty).unwrap(), SceneView::Guest.index(&m).unwrap());
        assert_eq!(record.first_person_owner(&empty).unwrap(), SceneView::Guest.first_person_owner(&m).unwrap());
        assert_eq!(record.projection(&empty).unwrap(), SceneView::Guest.projection(&m).unwrap());
        assert_eq!(record.force_full_lod(&empty).unwrap(), SceneView::Guest.force_full_lod(&m).unwrap());
        assert_eq!(record.vis_flags(&empty, MAIN_VIS).unwrap(), SceneView::Guest.vis_flags(&m, MAIN_VIS).unwrap());
        assert_eq!(record.eye_forward(&empty, MAIN_VIS).unwrap(), SceneView::Guest.eye_forward(&m, MAIN_VIS).unwrap());
        assert_eq!(record.category(&empty).unwrap(), SceneView::Guest.category(&m).unwrap());
        assert_eq!(record.sky(&empty).unwrap(), SceneView::Guest.sky(&m).unwrap());
        assert_eq!(record.sky_fade_fraction(&empty).unwrap(), SceneView::Guest.sky_fade_fraction(&m).unwrap());
        assert_eq!(record.sky_flat_ambient(&empty).unwrap(), SceneView::Guest.sky_flat_ambient(&m).unwrap());
        assert_eq!(record.lod_limit(&empty).unwrap(), SceneView::Guest.lod_limit(&m).unwrap());
        assert_eq!(record.rect(), Some(&rect_camera(&m).unwrap()));
        assert_eq!(record.items().map(|i| (i.screen_scale, i.position)), Some((0.5, [0.0, 6.0, 0.0])));
        assert!(SceneView::Guest.rect().is_none() && SceneView::Guest.items().is_none());
        // The record is the main view's: another view's globals are not in it.
        assert!(record.vis_flags(&empty, MAIN_VIS + 0x4000).is_err());
        assert!(record.eye_forward(&empty, MAIN_VIS + 0x4000).is_err());
    }

    #[test]
    fn the_view_keeps_the_camo_shader_and_its_function_inputs_together() {
        const GLOBALS: u32 = 0x20000;
        const TABLE: u32 = 0x21000;
        const SHADER: u32 = 0xe000_0001;
        let mut m = guest();
        m.put_u32(CAMO_GLOBALS, GLOBALS).put_u32(GLOBALS + CAMO_SHADER, SHADER)
            .put_u32(TAGS, TABLE)
            .put_u32(TABLE + 16, u32::from_be_bytes(*b"shad"))
            .put_u32(TABLE + 20, SHADER).put_u32(TABLE + 24, 0x22000)
            .put_u32(0x22020, 1).put_u32(0x22024, 0x22100)
            .put_u32(0x2213c, 1).put_u32(0x22140, 0x22200)
            .put_u32(0x22200, 7).put_u32(0x22204, 9);
        let records = publish(&m, &[ROOT]).unwrap();
        m.put_u32(GLOBALS + CAMO_SHADER, NONE);
        let next = publish(&m, &[ROOT]).unwrap();
        assert_eq!(SceneView::Record(&records.view).camo_shader(&FakeGuest::new()), Ok(SHADER));
        assert_eq!(SceneView::Record(&next.view).camo_shader(&m), Ok(NONE));
        for handle in [ROOT, CHILD] {
            for name in [7, 9] {
                assert!(records.functions(handle).unwrap().get(name).is_some());
                assert!(next.functions(handle).unwrap().get(name).is_none());
            }
        }
    }

    #[test]
    fn missing_overlay_and_constants_refuse_only_when_used_and_never_reread() {
        let mut m = guest();
        let invalid = view_record(&m).unwrap();
        m.put_u32(CAMO_GLOBALS, 0x20000);
        let unreadable = view_record(&m).unwrap();
        m.put_u32(0x20000 + CAMO_SHADER, 5).put_f32(OBJECT_LOD_SCALE, 3.0);
        assert_eq!(SceneView::Guest.camo_shader(&m), Ok(5));
        assert_eq!(SceneView::Record(&invalid).camo_shader(&m), Err(Refusal::Layout));
        assert_eq!(SceneView::Record(&unreadable).camo_shader(&m), Err(Refusal::Memory));
        assert_eq!(SceneView::Guest.object_scale(&m), Ok(3.0));
        assert_eq!(SceneView::Record(&unreadable).object_scale(&m), Err(Refusal::Memory));
    }

    /// Each published object goes with its function values: at least the
    /// zero name every property without a range input asks
    /// (`publish_answers::functions`). Tags that do not read publish none.
    #[test]
    fn publish_takes_each_objects_function_values() {
        let mut m = guest();
        assert!(publish(&m, &[ROOT, LAMP]).unwrap().functions(ROOT).is_none(), "no tags, no answers");
        m.put_u32(TAGS, 0x0002_0000).map(0x0002_0000, 0x100);
        let records = publish(&m, &[ROOT, LAMP]).unwrap();
        for handle in [ROOT, CHILD, LAMP] {
            let functions = records.functions(handle).unwrap_or_else(|| panic!("{handle:#x} published"));
            assert!(functions.get(0).is_some(), "the zero name of {handle:#x}");
        }
    }

    /// Answers cost the game thread per object, so only the objects the
    /// frame's walk draws take them: not a root published only for its
    /// attachment's light, and not the first person's owner, whose arms
    /// and weapon the first person's own walk evaluates (`viewmodels`).
    #[test]
    fn publish_answers_only_the_objects_the_walk_draws() {
        let mut m = guest();
        m.put_u32(TAGS, 0x0002_0000).map(0x0002_0000, 0x100);
        let records = publish(&m, &[CHILD]).unwrap();
        assert!(records.get(ROOT).is_some(), "the root's record goes with its attachment");
        assert!(records.functions(ROOT).is_none(), "the root is not walked");
        assert!(records.functions(CHILD).is_some());
        m.put_u32(sections::FIRST_PERSON_OWNER, LAMP);
        let records = publish(&m, &[ROOT, LAMP]).unwrap();
        assert!(records.get(LAMP).is_some(), "the owner's record is still published");
        assert!(records.functions(LAMP).is_none(), "the first person's owner");
        for handle in [ROOT, CHILD] {
            assert!(records.functions(handle).is_some(), "{handle:#x} is walked");
        }
    }

    #[test]
    fn publish_takes_each_visible_object_and_its_attachments_with_their_light_class() {
        let m = guest();
        let records = publish(&m, &[ROOT, LAMP]).unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(records.view.frame, 23);
        let root = records.get(ROOT).unwrap();
        assert_eq!(root.class, LightClass::Own);
        assert_eq!(root.parent, NONE);
        let cache = root.cache.unwrap();
        assert_eq!((cache.handle, cache.owner, cache.lit, cache.used_at), (0x7a00_0000, ROOT, 1, 22));
        assert_eq!(cache.lod_of(0), None);
        assert_eq!(cache.lod_of(1), None);
        assert_eq!(cache.lod_of(2), Some(2));
        assert_eq!(cache.history[1][0], 7);
        assert_eq!(cache.lighting_word(0), Some(ROOT));
        assert_eq!(cache.palette(), NONE);
        let child = records.get(CHILD).unwrap();
        assert_eq!(child.class, LightClass::Child { root: ROOT });
        assert_eq!(child.parent, ROOT);
        assert_eq!(child.cache.map(|c| c.handle), Some(0x7a00_0001));
        let lamp = records.get(LAMP).unwrap();
        assert_eq!(lamp.class, LightClass::Structure(4));
        assert_eq!(lamp.cache, None);
    }

    /// An attachment's refresh copies its root's sample and light
    /// (`lighting::refresh`): the root's record is published with it even
    /// when only the attachment is visible.
    #[test]
    fn publish_takes_an_attachments_root_with_it() {
        let m = guest();
        let records = publish(&m, &[CHILD]).unwrap();
        assert_eq!(records.get(CHILD).map(|r| r.class), Some(LightClass::Child { root: ROOT }));
        assert_eq!(records.get(ROOT).and_then(|r| r.cache).map(|c| c.owner), Some(ROOT));
        assert!(records.get(LAMP).is_none());
    }

    /// A record the body names but that names another object is not the
    /// object's (`0x0004ba96`): none is published, and none is made.
    #[test]
    fn a_record_owned_by_another_object_is_not_published() {
        let mut m = guest();
        m.put_u32(ENTRIES + 4, LAMP);
        let records = publish(&m, &[ROOT]).unwrap();
        assert_eq!(records.get(ROOT).unwrap().cache, None);
        assert_eq!(m.u32(ENTRIES + 4).unwrap(), LAMP);
    }

    #[test]
    fn an_attachment_chain_that_loops_is_an_error() {
        let mut m = guest();
        // The child names itself as its next sibling.
        m.put_u32(0x13000 + 0xc, CHILD);
        assert!(publish(&m, &[ROOT]).is_err());
    }

    #[test]
    fn the_item_view_holds_the_camouflage_handlers_state() {
        let mut m = guest();
        m.put_u32(0x004b_9f5c, 2).put_u8(0x004b_9f88, 1).put_f32(0x004b_9f78, 0.5).put_f32(0x004b_9f7c, 0.75);
        let camo = view_record(&m).unwrap().items.camo;
        assert_eq!(camo, frame_scene::CamoState { index: 2, off: 1, strengths: [0.5, 0.75] });
        let items = SceneView::Record(&view_record(&m).unwrap()).items().unwrap();
        assert_eq!((items.camo.index, items.camo.off, items.camo.strengths), (2, 1, [0.5, 0.75]));
    }

    /// The record holds the shader LOD inputs the guest held when it was
    /// taken: the next view's full-LOD byte and pixel scales change nothing.
    #[test]
    fn the_item_view_holds_the_lod_inputs_of_its_view() {
        let mut m = guest();
        m.put_u8(0x004b_a019, 1).put_f32(0x0048_5b28, 1.5).put_f32(0x0048_5b28 + 7 * 4, 2.5);
        let records = view_record(&m).unwrap();
        m.put_u8(0x004b_a019, 0).put_f32(0x0048_5b28, 9.0).put_f32(0x0048_5b28 + 7 * 4, 9.0);
        let lod = SceneView::Record(&records).items().unwrap().lod;
        assert_eq!((lod.double, lod.scales[0], lod.scales[7]), (Some(1), Some(1.5), Some(2.5)));
    }

    /// A scene-lit object takes the scene lighting's `+0x1c`, a
    /// structure-lit one its structure light's `+8`, and an index past the
    /// structure's count is published as out of range. Neither an own-lit
    /// root nor an attachment has a light.
    #[test]
    fn publish_takes_the_light_the_refresh_copies() {
        const SCENE: u32 = 0x18000;
        const STRUCTURE: u32 = 0x18200;
        const LIGHTS: u32 = 0x18400;
        let mut m = guest();
        m.put_u32(SCENE_LIGHTING, SCENE)
            .put_u8(SCENE + 0x1c, 0x51)
            .put_u8(SCENE + 0x1c + 0x53, 0x52)
            .put_u32(ACTIVE_STRUCTURE, STRUCTURE)
            .put_u32(STRUCTURE + 0x22c, 5)
            .put_u32(STRUCTURE + 0x230, LIGHTS)
            .put_u8(LIGHTS + 4 * 0x5c + 8, 0x61)
            .put_u8(LIGHTS + 4 * 0x5c + 8 + 0x53, 0x62);
        let records = publish(&m, &[ROOT, LAMP]).unwrap();
        let lamp = records.get(LAMP).unwrap().light.unwrap();
        let bytes = lamp.bytes().unwrap();
        assert_eq!((bytes[0], bytes[0x53]), (0x61, 0x62));
        assert_eq!(records.get(ROOT).unwrap().light, None);
        assert_eq!(records.get(CHILD).unwrap().light, None);
        // The lamp scene-lit (body +7 bit 0) takes the scene's light.
        m.put_u8(0x12000 + 0x2000 + 7, 1);
        let records = publish(&m, &[LAMP]).unwrap();
        assert_eq!(records.get(LAMP).unwrap().class, LightClass::Scene);
        let bytes = *records.get(LAMP).unwrap().light.unwrap().bytes().unwrap();
        assert_eq!((bytes[0], bytes[0x53]), (0x51, 0x52));
        // Past the structure's count.
        m.put_u8(0x12000 + 0x2000 + 7, 0).put_u32(STRUCTURE + 0x22c, 4);
        let records = publish(&m, &[LAMP]).unwrap();
        assert_eq!(records.get(LAMP).unwrap().light, Some(SourceLight::OutOfRange { index: 4, count: 4 }));
    }

    /// A root lit by its own record carries what the lighting step did
    /// with it on the view's frame. Other classes carry none.
    #[test]
    fn publish_takes_the_lighting_steps_answer_for_an_own_lit_root() {
        use frame_scene::{LightPass, PassStop};
        let m = guest();
        let stopped = LightPass::Stopped(PassStop::X87(3));
        let pass = |frame: u32, handle: u32| {
            assert_eq!((frame, handle), (23, ROOT), "asked of the own-lit root on the view's frame");
            stopped
        };
        let records = publish_with(&m, &[ROOT, LAMP], &pass).unwrap();
        assert_eq!(records.get(ROOT).unwrap().pass, Some(stopped));
        assert_eq!(records.get(CHILD).unwrap().pass, None);
        assert_eq!(records.get(LAMP).unwrap().pass, None);
    }

    /// The step's process-wide answer for a root it did not reach on the
    /// frame is `NotRun`.
    #[test]
    fn the_published_pass_of_a_root_the_step_did_not_reach_is_not_run() {
        assert_eq!(super::super::light_pass::published(0xdead_0001, ROOT), frame_scene::LightPass::NotRun);
    }

    /// The lightmap group goes with the records: inactive without a
    /// lightmap, and with one that lights the active structure, the row of
    /// each placement a placed object (type slot byte 6) names.
    #[test]
    fn publish_takes_the_lightmap_rows_the_placed_objects_name() {
        let m = guest();
        assert!(!publish(&m, &[ROOT]).unwrap().lightmap.active);
        const LIGHTMAP_AT: u32 = 0x18000;
        const GROUP: u32 = 0x18100;
        const BSP: u32 = 0x18200;
        const ROWS: u32 = 0x18300;
        let mut m = guest();
        m.put_u32(0x004e_0344, LIGHTMAP_AT)
            .put_u32(LIGHTMAP_AT + 0x80, 1)
            .put_u32(LIGHTMAP_AT + 0x84, GROUP)
            .put_u32(ACTIVE_STRUCTURE, BSP)
            .put_u32(BSP + 8, 7)
            .put_u32(GROUP + 4, 7)
            .put_u32(GROUP + 0x5c, ROWS)
            .put_u32(ROWS + 9 * 12 + 8, 0xabcd)
            // The lamp is placed, at placement 9 (high bits dropped).
            .put_u8(SLOTS + 12 * 2 + 3, PLACED_TYPE)
            .put_u16(0x12000 + 0x2000 + PLACEMENT, 0x0809);
        let records = publish(&m, &[ROOT, LAMP]).unwrap();
        assert!(records.lightmap.active);
        assert_eq!(records.lightmap.len(), 1);
        let row = records.lightmap.get(9).unwrap();
        // The block map does not read here: the row's residency is unknown.
        assert_eq!((row.identity, row.resident), (Some(0xabcd), None));
    }

    /// Every object gives its body's and shield's vitality for Halo 3
    /// materials, clamped to 0 to 1 (a NaN is 0), and no weapon values.
    #[test]
    fn an_objects_vitalities_are_its_body_values_clamped() {
        use frame_scene::object::{BODY_VITALITY, HEAT, SHIELD_VITALITY};
        let mut m = guest();
        m.put_f32(0x12000 + 0xec, 0.25).put_f32(0x12000 + 0xf0, 3.0);
        let f = object_functions(&m, ROOT);
        assert_eq!((f.get(BODY_VITALITY), f.get(SHIELD_VITALITY)), (Some(0.25), Some(1.0)));
        assert_eq!(f.get(HEAT), None, "not a weapon");
        m.put_f32(0x12000 + 0xec, f32::NAN).put_f32(0x12000 + 0xf0, -1.0);
        let f = object_functions(&m, ROOT);
        assert_eq!((f.get(BODY_VITALITY), f.get(SHIELD_VITALITY)), (Some(0.0), Some(0.0)));
    }

    /// Every object has a random glow that one object keeps; a unit also
    /// gives `talking` (its dialogue block's line word positive) and its
    /// driver seat's power twice (the seat's power and the occupied
    /// boost), clamped; a body of another kind gives none of the unit's.
    #[test]
    fn a_units_speech_and_seat_power_are_its_body_values() {
        use frame_scene::object::{DRIVER_SEAT_POWER, OCCUPIED_BOOST, RANDOM_GLOW, TALKING};
        const BODY: u32 = 0x12000;
        let mut m = guest();
        // The dialogue block at body + 0x100, its line word positive.
        m.put_u16(BODY + 0x12c + 0x216, 0x100).put_u16(BODY + 0x100 + 0x0c, 1).put_f32(BODY + 0x12c + 0x130, 0.5);
        let f = object_functions(&m, ROOT);
        assert_eq!((f.get(TALKING), f.get(DRIVER_SEAT_POWER), f.get(OCCUPIED_BOOST)), (Some(1.0), Some(0.5), Some(0.5)));
        let glow = f.get(RANDOM_GLOW).unwrap();
        assert!((0.0..1.0).contains(&glow));
        assert_eq!(object_functions(&m, ROOT).get(RANDOM_GLOW), Some(glow), "one object keeps its value");
        assert_ne!(object_functions(&m, LAMP).get(RANDOM_GLOW), Some(glow), "another has its own");
        // A line that has ended, a power above 1 and a NaN.
        m.put_u16(BODY + 0x100 + 0x0c, 0).put_f32(BODY + 0x12c + 0x130, 3.0);
        let f = object_functions(&m, ROOT);
        assert_eq!((f.get(TALKING), f.get(DRIVER_SEAT_POWER)), (Some(0.0), Some(1.0)));
        m.put_f32(BODY + 0x12c + 0x130, f32::NAN);
        assert_eq!(object_functions(&m, ROOT).get(DRIVER_SEAT_POWER), Some(0.0));
        // Not a unit: a scenery body (type 6) gives none of them.
        m.put_u8(BODY + 0xaa, 6);
        let f = object_functions(&m, ROOT);
        assert_eq!((f.get(TALKING), f.get(DRIVER_SEAT_POWER)), (None, None));
        assert!(f.get(RANDOM_GLOW).is_some());
    }
}
