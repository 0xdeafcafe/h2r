//! Dynamic decals and model decorators extracted from the native portal flood.
//! Each decal mode queues its groups at the corresponding position in the frame.

use std::sync::{Arc, Mutex};

use guest_layout::memory::GuestMemory;
use native_render::decal::Mode;

use hooks::{BuildError, Builder, Feature, Manifest};

pub const ID: &str = "native-decals";

pub fn on(_: &hooks::Switches) -> bool {
    true
}

/// What draws the open view's decals of a mode: the game's glue over the
/// device.
pub trait Host: Send + Sync {
    /// The mode wrapper's call for `mode`: pushes the open view's decals
    /// of that mode (`scene_step::with_open`, `decal_scene::groups`) as
    /// frame ops.
    fn mode(&self, mem: &dyn GuestMemory, mode: Mode);
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot).
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Read the current view's surface records from the Rust portal flood.
pub(crate) fn collect(mem: &mut dyn GuestMemory, visible: &scene_extract::visibility::GameSections) {
    if visible.clusters.is_empty() {
        return;
    }
    let read = crate::native_world::Mem(mem);
    crate::scene_step::with_builder(|builder| {
        let view = builder.view().expect("one_frame: surface view");
        let player = view.key.player;
        let [top, left, bottom, right] = view.camera.viewport;
        let decals = scene_extract::decals::extract_clusters(&read, &visible.clusters, builder)
            .expect("one_frame: decal scene");
        if let Some(decals) = decals {
            assert_eq!(decals.remainder, 0, "one_frame: unreadable visible decal");
        }
        // The placements' instances come from the map's decorator records
        // the native load mounted; until that load is ready the view has
        // no decorators, as it has no world.
        if let scene_extract::visibility::objects::Clip::Frusta(windows) = &visible.clip
            && let Some(records) = crate::native_decorators::records(&*read.0)
        {
            let frustum = visible.view.as_ref().expect("one_frame: decorator view frustum");
            scene_extract::decorators::frame(&read, frustum, windows, &records, builder);
        }
        if let Some((_, unread)) = scene_extract::weather::extract_clusters(&read, &visible.clusters, player,
            [left, top, right, bottom], builder).expect("one_frame: weather scene") {
            assert_eq!(unread, 0, "one_frame: unreadable weather element");
            register_plates(&*read.0, &builder.view().expect("one_frame: weather view").effects);
        }
    });
    crate::native_decorators::draw_scene(mem);
}

/// Registers the bitmaps of the view's weather plates with the effect
/// stage (`native_render::effect_bitmaps`), which draws each plate the
/// guest places (`native_render::weather_scene::placed`). A bitmap the host
/// cannot register is a gap, logged once by name.
fn register_plates(mem: &dyn GuestMemory, effects: &frame_scene::effect::Effects) {
    // No host when native rendering is off (headless): the plates draw nothing.
    let Some(host) = crate::native_particles::HOST.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return;
    };
    for plate in effects.plates() {
        for bitmap in plate.bitmaps {
            if let Err(cause) = host.register_bitmap(mem, bitmap, 0) {
                crate::gap::once(format_args!("one_frame: weather plate bitmap {bitmap:#x}: {cause}"));
            }
        }
    }
}

/// Queue only the decal modes belonging at this position in the graph.
pub(crate) fn draw(mem: &dyn GuestMemory, modes: std::ops::RangeInclusive<i16>) {
    // No host when native rendering is off (headless): the decals draw nothing.
    let Some(host) = host() else { return };
    for mode in modes {
        host.mode(mem, Mode::from_guest(mode).expect("one_frame: decal mode"));
    }
}

pub struct NativeDecals;

impl Feature for NativeDecals {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Dynamic decals drawn by the native GPU renderer from the scene").always_on()
            .doc("docs/engine/native-render/objects/native-decals.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        // The views read the decal store the game builds in Rust
        // (`sim_bridge::sim_decal_build`), not the guest's arena.
        scene_extract::decals::install_store(Some(Arc::new(DecalStore)));
        Ok(())
    }
}

/// The decal store as the last simulation step left it
/// (`sim_bridge::sim_decal_build::lend`).
struct DecalStore;

impl scene_extract::decals::StoreSource for DecalStore {
    fn with(&self, f: &mut dyn FnMut(&sim_effects::decals::Decals, &dyn sim_effects::decals::Allocator)) {
        sim_bridge::sim_decal_build::lend(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::effect::{EffectItem, WeatherPlate};
    use frame_scene::{RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};

    fn plate(element: u16, extent: [f32; 2]) -> WeatherPlate {
        WeatherPlate {
            element,
            player: 0,
            window: [0, 0, 640, 480],
            bitmaps: [1, 2, 3],
            layer_scale: [1.0; 3],
            scroll: [[0.0; 2]; 3],
            extent,
            size: [1.0; 3],
            tint: [1.0; 3],
            fill: [0.0; 3],
            scale: 1.0,
            limit: 0.0,
        }
    }

    struct Flat;

    impl GuestMemory for Flat {
        fn read(&self, _: u32, out: &mut [u8]) -> Result<(), guest_layout::memory::MemFault> {
            out.fill(0);
            Ok(())
        }
        fn write(&mut self, _: u32, _: &[u8]) -> Result<(), guest_layout::memory::MemFault> {
            Ok(())
        }
    }

    #[test]
    fn weather_plates_with_no_host_draw_nothing() {
        // Headless runs install no host: the plate step returns, it does not panic.
        crate::native_particles::HOST.lock().unwrap_or_else(|e| e.into_inner()).take();
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey { kind: ViewKind::Game, player: 0, view: 0 },
            RenderCamera {
                position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0,
                projection_xy: None, viewport: [0, 0, 480, 640], near: 0.1, far: 100.0,
            },
        )
        .unwrap();
        b.push_effect(EffectItem::WeatherPlate(plate(0, [1.0, 2.0]))).unwrap();
        let scene = b.seal(Stamp::default()).unwrap();
        register_plates(&Flat, &scene.views[0].effects);
        draw(&Flat, 0..=3);
    }

    #[test]
    fn a_view_with_weather_carries_its_plates_into_the_frame() {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey { kind: ViewKind::Game, player: 0, view: 0 },
            RenderCamera {
                position: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                fov: 1.0,
                projection_xy: None,
                viewport: [0, 0, 480, 640],
                near: 0.1,
                far: 100.0,
            },
        )
        .unwrap();
        b.push_effect(EffectItem::WeatherPlate(plate(0, [1.0, 2.0]))).unwrap();
        b.push_effect(EffectItem::WeatherPlate(plate(1, [2.0, 1.0]))).unwrap();
        let scene = b.seal(Stamp::default()).unwrap();
        let effects = &scene.views[0].effects;
        assert_eq!(effects.plates().map(|p| p.element).collect::<Vec<_>>(), [0, 1]);
    }
}
