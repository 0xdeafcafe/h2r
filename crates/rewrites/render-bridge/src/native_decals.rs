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
            for plate in builder.view().expect("one_frame: weather view").effects.plates() {
                let range = native_render::weather_place::Input {
                    kind: 3,
                    near: plate.extent[0],
                    far: plate.extent[1],
                    flags: [false, false, true],
                    scale: read.0.f32(0x0048_565c).expect("one_frame: weather depth scale"),
                };
                if native_render::weather_place::place(range).is_some() {
                    panic!("one_frame: weather plate {} scene colour composite", plate.element);
                }
            }
        }
    });
    crate::native_decorators::draw_scene(mem);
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
