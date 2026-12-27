//! The scene's decals drawn natively (docs/graphics/retire-d3d-decals.md).
//! At each mode call of a view (`render_bridge::native_decals::Host`) the
//! open view's decals of that mode, the scene's own
//! (`native_render::decal_scene::groups`), are pushed as one stage in the
//! group's slot, with no guest draw to copy from. What a draw is made of,
//! and the stage, are `level_objects::decals`', which draws a level's own
//! decals with no game too; the running map and its data are held here.
//!
//! An item that cannot be drawn is a named `scene_dropped_decal_<cause>`
//! (`decal_scene::Dropped`); the guest's decal draw is never the answer.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use frame_scene::decal::DecalItem;
use frame_types::SlotAt;
use guest_layout::memory::GuestMemory;
use level_objects::decals::{BITMAP_LIMIT, Caches, DecalPass, MapData, ModeDraws, Program, Texture, carried, vertices_of, window};
pub use level_objects::decals::{DecalBitmap, texture_view};
use native_render::decal::{Mode, Vertex};
use native_render::decal_material;
use native_render::decal_scene::{self, Dropped};
use native_render::stage::{FrameOp, frame_builder};

use crate::native_map::NativeMap;

/// Draws the scene's decals at each mode call.
pub fn install() {
    let Ok(switches) = hooks::Switches::from_env() else { return };
    if !render_bridge::native_decals::on(&switches) {
        return;
    }
    render_bridge::native_decals::set_host(Arc::new(Scene { caches: Caches::default() }));
}

/// Decoded bitmaps by key; cleared when it grows past [`BITMAP_LIMIT`].
static BITMAPS: Mutex<Option<HashMap<u64, Arc<DecalBitmap>>>> = Mutex::new(None);

/// The running map, opened once per map load for [`map_bitmap`] and the
/// decal data ([`with_data`]).
type Opened = Option<(u64, NativeMap, assets::ResourceFiles)>;

static MAP: Mutex<Opened> = Mutex::new(None);

fn ensure_open(opened: &mut Opened, mem: &dyn GuestMemory, generation: u64) -> Result<(), &'static str> {
    if opened.as_ref().is_none_or(|(g, ..)| *g != generation) {
        let (map, files) = crate::native_map::open(&map_name(mem)?).map_err(|_| "map_unopened")?;
        *opened = Some((generation, map, files));
    }
    Ok(())
}

/// The running map's name (`CACHE_MAP_NAME`).
fn map_name(mem: &dyn GuestMemory) -> Result<String, &'static str> {
    let bytes = mem.bytes(guest_layout::global::CACHE_MAP_NAME.base, 32).map_err(|_| "map_name")?;
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    let name = String::from_utf8_lossy(&bytes[..end]).into_owned();
    if name.is_empty() { Err("map_name") } else { Ok(name) }
}

/// Image `image` of bitmap tag `bitmap`, decoded from the running map once
/// per map load ([`DecalBitmap::decode`]).
pub fn map_bitmap(mem: &dyn GuestMemory, bitmap: u32, image: u32) -> Result<Arc<DecalBitmap>, &'static str> {
    let generation = render_bridge::native_map_work::generation();
    let mut h = std::hash::DefaultHasher::new();
    (generation, "map", bitmap, image).hash(&mut h);
    let key = h.finish();
    if let Some(b) = BITMAPS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|c| c.get(&key)) {
        return Ok(Arc::clone(b));
    }
    let mut opened = MAP.lock().unwrap_or_else(|e| e.into_inner());
    ensure_open(&mut opened, mem, generation)?;
    let (_, map, files) = opened.as_mut().ok_or("map_unopened")?;
    let b = Arc::new(DecalBitmap::decode(map, files, key, map::TagId(bitmap), image)?);
    let mut cached = BITMAPS.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cached.get_or_insert_with(HashMap::new);
    if cache.len() >= BITMAP_LIMIT {
        cache.clear();
    }
    cache.insert(key, Arc::clone(&b));
    Ok(b)
}

/// The running map's decal data, by the map load it was made in.
static DATA: Mutex<Option<(u64, MapData)>> = Mutex::new(None);

/// The decal data of the running map, made on first use after a map load.
/// A map whose engine vertex shader 3 cannot draw is a named panic.
fn with_data<R>(mem: &dyn GuestMemory, f: impl FnOnce(&mut MapData, &NativeMap) -> R) -> Result<R, &'static str> {
    let generation = render_bridge::native_map_work::generation();
    let mut opened = MAP.lock().unwrap_or_else(|e| e.into_inner());
    ensure_open(&mut opened, mem, generation)?;
    let (_, map, _) = opened.as_mut().ok_or("map_unopened")?;
    let mut data = DATA.lock().unwrap_or_else(|e| e.into_inner());
    if data.as_ref().is_none_or(|(g, _)| *g != generation) {
        let loaded = MapData::load(map).unwrap_or_else(|why| panic!("decals: engine vertex shader 3: {why}"));
        *data = Some((generation, loaded));
    }
    let (_, data) = data.as_mut().ok_or("map_unopened")?;
    Ok(f(data, map))
}

/// The image of `item`'s decal, decoded from the map.
fn texture(mem: &dyn GuestMemory, item: &DecalItem) -> Result<Arc<DecalBitmap>, &'static str> {
    let (bitmap, image) = with_data(mem, |data, map| data.image(map, item.bitmap, item.image))??;
    map_bitmap(mem, bitmap, image)
}

/// The vertex program of the running map and the registers it is fed.
fn program_of(mem: &dyn GuestMemory) -> Result<Program, &'static str> {
    with_data(mem, |data, _| data.program().clone())
}

/// Pushes the open view's decals of a mode.
struct Scene {
    caches: Caches,
}

impl render_bridge::native_decals::Host for Scene {
    fn mode(&self, mem: &dyn GuestMemory, mode: Mode) {
        let open = render_bridge::scene_step::with_open(|open| {
            let (scene, view) = open?;
            let group = decal_scene::groups(scene, view).into_iter().find(|g| g.mode == mode)?;
            // The program reads the fog ramps the frame graph makes from
            // the view's fog block (`program::GAME_VIEW_GIVEN`).
            if view.view_fog.is_none() {
                panic!(
                    "decals: view {} has no fog block for c[12..17]",
                    view.key.view
                );
            }
            let items: Vec<(DecalItem, Vec<Vertex>)> = group
                .items
                .iter()
                .map(|&i| (i.clone(), vertices_of(scene.decal_vertices_of(i))))
                .collect();
            Some((view.key.view, group.slot, window(view.camera.viewport), items))
        });
        let Some((view, slot, clip, items)) = open else { return };
        let Ok(offset) = mem.u32(decal_material::OFFSET_CONSTANT_ADDRESS) else {
            panic!("decals: the polygon offset constant [{:#010x}] does not read", decal_material::OFFSET_CONSTANT_ADDRESS);
        };
        let of_mode = ModeDraws::new(mode, offset).unwrap_or_else(|why| panic!("decals: the {mode:?} material: {why}"));
        let Ok(program) = program_of(mem) else {
            Dropped::Unread.count(items.len() as u64);
            return;
        };
        let mut draws = Vec::with_capacity(items.len());
        for (item, vertices) in items {
            if vertices.is_empty() || vertices.len() % 4 != 0 {
                Dropped::Geometry.count(1);
                continue;
            }
            let Ok(texture) = texture(mem, &item) else {
                Dropped::Bitmap.count(1);
                continue;
            };
            draws.push(of_mode.draw(&program, vertices, item.colour, Texture::Bitmap(texture), clip));
        }
        if draws.is_empty() {
            return;
        }
        let pass = DecalPass {
            draws: Arc::new(Mutex::new(draws)),
            caches: self.caches.clone(),
            frame: crate::presents::presents(),
            whole: false,
        };
        frame_builder().push(FrameOp::Stage { slot: SlotAt { slot: carried(slot), view }, stage: Box::new(pass) });
    }
}
