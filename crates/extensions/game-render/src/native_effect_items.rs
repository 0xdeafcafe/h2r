//! The game's side of the contrail and effect-quad stage
//! (docs/rewrites/native-render/objects/native-particles.md, "Contrails and effect quads"): at
//! the dynamic upload helper `0x0004b220` the sorted contrail handler's
//! draw becomes an item of the open view's effects
//! ([`frame_scene::effect::Ribbon`]) with its vertices, as the builder
//! generated them, and the material its setup (`0x00043720`) left
//! (`render_bridge::effect_materials`). The frame graph's `ribbons` stage
//! draws the item (`native_render::frame_graph`); the guest's draw never
//! runs.
//!
//! The item's bitmap is decoded from the running map here and registered
//! with the stage ([`native_render::effect_bitmaps`]), once a map.
//!
//! A call this cannot make an item of panics by name: a contrail with no
//! setup's inputs, a geometry the builder's call refuses, a bitmap that
//! does not decode, no open view, and an effect quad that is not the UI's
//! inline rectangle (the image has no other producer of one).

use std::sync::{Arc, Mutex};

use frame_scene::effect::{EffectItem, EffectMaterial, Ribbon};
use guest_layout::memory::GuestMemory;
use native_render::camera::GuestRead;
use native_render::effect_geometry::{self, Kind};
use native_render::particle_set::SpriteBitmap;

use crate::native_map::NativeMap;

struct Read<'a>(&'a dyn GuestMemory);

impl GuestRead for Read<'_> {
    fn read_u32(&self, address: u32) -> Option<u32> {
        self.0.u32(address).ok()
    }
}

/// The running map, opened for its bitmaps.
struct Opened {
    generation: u64,
    map: NativeMap,
    files: assets::ResourceFiles,
}

static OPENED: Mutex<Option<Opened>> = Mutex::new(None);

/// Registers the image `image` of the bitmap tag `datum` with the stage,
/// decoded from the running map the first time it is named. A new map
/// forgets the last map's.
pub(crate) fn register(mem: &dyn GuestMemory, datum: u32, image: i16) -> Result<(), &'static str> {
    let generation = render_bridge::native_map_work::generation();
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    if opened.as_ref().is_none_or(|o| o.generation != generation) {
        native_render::effect_bitmaps::clear();
        let name = crate::health::loaded_map_name(mem).ok().filter(|n| !n.is_empty()).ok_or("map_name")?;
        let (map, files) = crate::native_map::open(&name).map_err(|_| "map_unopened")?;
        *opened = Some(Opened { generation, map, files });
    }
    if native_render::effect_bitmaps::get(datum, image).is_some() {
        return Ok(());
    }
    if datum == u32::MAX {
        return Err("bitmap_default");
    }
    let index = usize::try_from(image).map_err(|_| "image_index")?;
    let o = opened.as_mut().ok_or("map_unopened")?;
    let id = o
        .map
        .tags()
        .iter()
        .find(|t| t.group == map::FourCC(*b"bitm") && t.id.0 == datum)
        .map(|t| t.id)
        .ok_or("bitmap_tag")?;
    let decoded = native_render::load::decode_image(&mut o.map, &mut o.files, id, index).ok_or("bitmap_decode")?;
    native_render::effect_bitmaps::register(datum, image, Arc::new(SpriteBitmap { tag: id.0, image: decoded }));
    Ok(())
}

/// The name of the bitmap tag `datum` in the map opened for the
/// registered bitmaps (`render.effects`); none before one opened.
pub(crate) fn bitmap_name(datum: u32) -> Option<String> {
    let mut opened = OPENED.lock().unwrap_or_else(|e| e.into_inner());
    let o = opened.as_mut()?;
    o.map.tag(map::TagId(datum)).ok().and_then(|t| t.name.clone())
}

/// The dynamic upload helper's call whose frame is at `esp`, for
/// `Host::try_dynamic`: true when it is made an item and the guest's draw
/// is cut. A call that is not a contrail's or an effect quad's, or is at
/// the other of the two sites, or is the UI's inline rectangle (the HUD's
/// own), is not this stage's: false.
pub(crate) fn draw(mem: &mut dyn GuestMemory, esp: u32, data: Option<u32>) -> bool {
    let Some(builder) = esp.checked_add(16).and_then(|at| mem.u32(at).ok()) else { return false };
    let (kind, stride) = match builder {
        effect_geometry::CONTRAIL_BUILD => (Kind::Contrail, 24),
        effect_geometry::EFFECT_QUAD_BUILD => (Kind::EffectQuad, 20),
        _ => return false,
    };
    if !matches!((kind, data), (Kind::EffectQuad, None) | (Kind::Contrail, Some(_))) {
        return false;
    }
    let return_address = mem.u32(esp).unwrap_or(0);
    if return_address == guest_layout::points::ui_render::RECT_SUBMIT_RETURN {
        return false;
    }
    let call = effect_geometry::read_call(&Read(mem), esp, stride)
        .unwrap_or_else(|cause| unimplemented!("{kind:?}: the dynamic draw at {return_address:#x} is refused ({cause:?})"));
    if kind == Kind::EffectQuad {
        // The lifted image passes the builder `0x00052020` at one site only
        // (`0x00052cd3` in `0x00052040`, returning to `RECT_SUBMIT_RETURN`),
        // and `0x00052040`'s callers (`0x0013e895`, `0x0013c1d6`,
        // `0x00236870`) are all the UI's: no effect has a quad of its own.
        unimplemented!(
            "effect_quad: a dynamic effect quad from {return_address:#x}: the image's only effect-quad producer is the UI rectangle, which returns to {:#x}",
            guest_layout::points::ui_render::RECT_SUBMIT_RETURN
        );
    }
    let data = data.unwrap_or(call.context);
    let vertices = effect_geometry::read_generated(&Read(mem), data, &call)
        .unwrap_or_else(|cause| unimplemented!("contrail: its generated stream at {data:#x} does not read ({cause:?})"));
    let inputs = render_bridge::effect_materials::take_contrail_inputs(call.context)
        .unwrap_or_else(|| unimplemented!("contrail: no setup holds inputs for its context {:#x}", call.context));
    if let Err(cause) = register(&*mem, inputs.bitmap, inputs.image) {
        unimplemented!("contrail: bitmap {:#x} image {}: {cause}", inputs.bitmap, inputs.image);
    }
    let material = EffectMaterial {
        bitmap: inputs.bitmap,
        image: inputs.image,
        blend: inputs.blend,
        flags: inputs.flags,
        map_flags: inputs.map_flags,
    };
    // The contrail's datum is the first word of the builder's context
    // (`engine::contrail_ribbon`: `ribbon + 0`).
    let effect = mem.u32(call.context).map_or(u16::MAX, |c| c as u16);
    let item = EffectItem::Ribbon(Ribbon { effect, vertices, stride: call.stride, material });
    if let Err(cause) = render_bridge::scene_step::push_effect(item) {
        unimplemented!("contrail: no view to draw it in ({cause:?})");
    }
    render_bridge::native_layers::count(15, "contrail_item", 1);
    true
}
