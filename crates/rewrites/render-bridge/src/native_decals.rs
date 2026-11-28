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
        if let scene_extract::visibility::objects::Clip::Frusta(windows) = &visible.clip {
            scene_extract::decorators::frame(&read, windows, builder);
        }
        if let Some((_, unread)) = scene_extract::weather::extract_clusters(&read, &visible.clusters, player,
            [left, top, right, bottom], builder).expect("one_frame: weather scene") {
            assert_eq!(unread, 0, "one_frame: unreadable weather element");
            let scale = read.0.f32(0x0048_565c).expect("one_frame: weather depth scale");
            settle_plates(&builder.view().expect("one_frame: weather view").effects, scale);
        }
    });
    crate::native_decorators::draw_scene(mem);
}

/// The weather plates already in the view's effects (they reach the frame
/// with the rest of the view's scene), placed by the guest's range test
/// (`native_render::weather_place`, kind 3). A refused plate is one the
/// guest does not draw either. A placed plate has no slot 9 pass that
/// samples the view's colour yet, so it is counted
/// `scene_dropped_weather_plate_snapshot` (`native_render::weather_scene`).
/// Returns (placed, refused).
pub(crate) fn settle_plates(effects: &frame_scene::effect::Effects, scale: f32) -> (u64, u64) {
    let (mut placed, mut refused) = (0, 0);
    for plate in effects.plates() {
        let range = native_render::weather_place::Input {
            kind: 3,
            near: plate.extent[0],
            far: plate.extent[1],
            flags: [false, false, true],
            scale,
        };
        if native_render::weather_place::place(range).is_some() {
            placed += 1;
        } else {
            refused += 1;
        }
    }
    native_render::weather_scene::drop_plates(native_render::weather_scene::Dropped::Snapshot, placed);
    (placed, refused)
}

/// Queue only the decal modes belonging at this position in the graph.
pub(crate) fn draw(mem: &dyn GuestMemory, modes: std::ops::RangeInclusive<i16>) {
    let Some(host) = host() else {
        let has_decals = crate::scene_step::with_open(|v| v.is_some_and(|(scene, view)| !scene.decals_of(view).is_empty()));
        assert!(!has_decals, "one_frame: decal stage host");
        return;
    };
    for mode in modes {
        host.mode(mem, Mode::from_guest(mode).expect("one_frame: decal mode"));
    }
}

pub struct NativeDecals;

impl Feature for NativeDecals {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "Dynamic decals drawn by the native GPU renderer from the scene")
            .doc("docs/graphics/native-decals-research.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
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
        }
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
        let before = native_render::weather_scene::counters().find(|c| c.0 == "scene_dropped_weather_plate").unwrap().1;
        let scene = b.seal(Stamp::default()).unwrap();
        let effects = &scene.views[0].effects;
        assert_eq!(effects.plates().map(|p| p.element).collect::<Vec<_>>(), [0, 1]);
        // Plate 0's range places; plate 1's far end is nearer than its near end.
        assert_eq!(settle_plates(effects, 1.0), (1, 1));
        let after = native_render::weather_scene::counters().find(|c| c.0 == "scene_dropped_weather_plate").unwrap().1;
        assert!(after > before);
    }
}
