//! Map inputs, filtered world overlays and camera-dependent gameplay batches.
//! A snapshot starts with an empty cache and takes the same path as a window.
use std::collections::BTreeSet;

use scenario_edit::BlockKind;
use scenario_edit::gameplay_view::{Annotation, AreaDress, Marks, Projected, Target};
use scenario_edit::geometry::Camera;
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::game_markers::Palette;
use scenario_edit::render::Viewport;

use super::desk::Desk;
use super::stage::MapFiles;
#[cfg(feature = "native")]
use super::playtest;
use super::{gameplay, mirror, nav, upload_collision};

#[derive(Default)]
pub(crate) struct Placements {
    sources: gameplay::Sources,
    source_rev: Option<(u64, u64)>,
    palette: Palette,
    tags_rev: Option<u64>,
    index: Vec<Annotation>,
    linked: BTreeSet<(BlockKind, usize)>,
    layers: Option<Layers>,
    markers_rev: Option<u64>,
    playtest_rev: Option<u64>,
    labels_for: Option<(Option<variants::GameType>, u64)>,
    pub(crate) labels: Vec<mirror::Label>,
    view: Option<(Camera, [u32; 2], Option<Target>)>,
    /// The outliner filter the current marks were made for.
    filter: Option<String>,
    pub(crate) projected: Option<Projected>,
    /// The map the hill look was last read for (its shown name, and
    /// whether the session had it open), so it is read once a map and
    /// again once the map has opened.
    hill_for: Option<(Option<String>, bool)>,
    /// What that read gave: the shader's name, or why there is none.
    hill: Option<Result<String, String>>,
}

/// Reads the shown map's hill look, with its shader's name; an error says
/// what the map lacks.
#[cfg(feature = "native")]
pub(crate) fn read_hill_look(from: &dyn MapFiles) -> Result<(native_render::markers_hill::HillLook, String), String> {
    let mut map = from.open_shown()?;
    let mut files = from.shown_raw()?;
    let look = native_render::markers_hill::HillLook::read(&mut map, &mut files)?;
    let name = map
        .tags()
        .iter()
        .find(|t| t.id == look.shader)
        .and_then(|t| t.name.clone())
        .unwrap_or_else(|| look.shader.to_string());
    Ok((look, name))
}

/// The shown map's hill look (`native_render::markers_hill`), and its
/// shader's name; none when no map is open, or the map has no hill shader
/// or it does not read, when the areas' boundaries stand as a plain glow.
/// With a level open (`open`) a failure is said on stderr once a map.
#[cfg(feature = "native")]
fn hill_look(from: &dyn MapFiles, open: bool) -> (Option<std::sync::Arc<native_render::markers_hill::HillLook>>, Result<String, String>) {
    match read_hill_look(from) {
        Ok((look, name)) => (Some(std::sync::Arc::new(look)), Ok(name)),
        Err(e) => {
            if open {
                eprintln!("hill strip: {e}; the areas' boundaries draw as a plain glow");
            }
            (None, Err(e))
        }
    }
}

impl Placements {
    /// The camera and the picture's size the marks are packed for.
    pub(crate) fn view(&self) -> Option<(&Camera, [u32; 2])> {
        self.view.as_ref().map(|(camera, size, _)| (camera, *size))
    }

    /// The map the hill look was read for, and what the read gave.
    pub(crate) fn hill_read(&self) -> Option<(Option<String>, Result<String, String>)> {
        Some((self.hill_for.as_ref()?.0.clone(), self.hill.clone()?))
    }

    /// Reads the hill look when the map on show is another one.
    #[cfg(feature = "native")]
    fn sync_hill(&mut self, vp: &mut Viewport, device: &wgpu::Device, queue: &wgpu::Queue, files: Option<&dyn MapFiles>, open: bool) {
        let Some(files) = files else {
            return;
        };
        let hill_for = (files.shown_name().map(str::to_owned), open);
        if self.hill_for.as_ref() != Some(&hill_for) {
            let (look, read) = hill_look(files, open);
            vp.set_hill_look(device, queue, look);
            self.hill_for = Some(hill_for);
            self.hill = Some(read);
        }
    }

    /// Returns true if an unchanged screen pointer needs a fresh hit test.
    pub(crate) fn sync(
        &mut self,
        vp: &mut Viewport,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        desk: &Desk<'_>,
        files: Option<&dyn MapFiles>,
        linked: &BTreeSet<(BlockKind, usize)>,
        camera: &Camera,
        size: [u32; 2],
        hover: Option<Target>,
        models_changed: bool,
    ) -> bool {
        let session = desk.session;
        let size = size.map(|n| n.clamp(1, 8192));
        let layers = desk.layers;
        let source_rev = (session.world_rev(), session.placement_rev());
        let source_changed = self.source_rev != Some(source_rev) || models_changed;
        if source_changed {
            self.sources = gameplay::Sources::read(session);
            self.source_rev = Some(source_rev);
        }
        let palette_changed = self.tags_rev != Some(desk.tags_rev());
        if palette_changed {
            self.palette = desk.palette();
            self.tags_rev = Some(desk.tags_rev());
        }
        // The open map's hill look (its shader and bitmap), for the hills'
        // retail strips; not while the Tags tool browses another map.
        #[cfg(feature = "native")]
        if desk.browsing.is_none() {
            self.sync_hill(vp, device, queue, files, session.is_open());
        }
        #[cfg(not(feature = "native"))]
        let _ = files;
        let layers_changed = self.layers.as_ref() != Some(layers);
        let linked_changed = self.linked != *linked;
        let markers_changed = self.markers_rev != Some(session.markers_rev());
        let placement_filter_changed = layers_changed
            && self.layers.as_ref().is_none_or(|old| {
                scenario_edit::layout::BLOCKS
                    .iter()
                    .any(|b| old.placement(b.kind) != layers.placement(b.kind))
            });
        let annotation_filter_changed = placement_filter_changed
            || (layers_changed
                && self.layers.as_ref().is_none_or(|old| {
                    old.visible(LayerId::Markers) != layers.visible(LayerId::Markers)
                        || LayerId::VOLUMES
                            .iter()
                            .any(|&v| old.visible(v) != layers.visible(v))
                }));
        let index_changed = source_changed || annotation_filter_changed || linked_changed;
        if index_changed {
            self.index = self.sources.index(session.markers(), layers, linked);
        }
        let model_filter_changed = layers_changed
            && self.layers.as_ref().is_none_or(|old| {
                scenario_edit::layout::BLOCKS
                    .iter()
                    .any(|b| old.scene_placement(b.kind) != layers.scene_placement(b.kind))
            });
        if (source_changed || model_filter_changed || linked_changed || markers_changed)
            && let Some(scene) = session.scene()
        {
            let shown: Vec<_> = session
                .markers()
                .iter()
                .copied()
                .filter(|m| layers.scene_placement(m.block))
                .collect();
            vp.set_linked_models(device, scene, &shown, &session.selection(), linked);
        }

        // Navigation arrivals and selection changes bump markers_rev. A
        // change to just one overlay group's layer mask affects that group.
        let mask_changed = |ids: &[LayerId]| {
            self.layers
                .as_ref()
                .is_none_or(|old| ids.iter().any(|&id| old.visible(id) != layers.visible(id)))
        };
        let object_collision_changed =
            layers.visible(LayerId::ObjectCollision) && placement_filter_changed;
        if source_changed
            || markers_changed
            || mask_changed(&LayerId::COLLISION)
            || object_collision_changed
        {
            upload_collision(vp, device, desk);
        }
        if source_changed || markers_changed || mask_changed(&LayerId::NAVIGATION) {
            nav::upload(vp, device, desk);
        }
        #[cfg(feature = "native")]
        {
            let changed = source_changed || markers_changed || mask_changed(&LayerId::PLAYTEST);
            if changed || self.playtest_rev != Some(desk.playtest.rev) {
                playtest::upload(vp, device, desk);
                self.playtest_rev = Some(desk.playtest.rev);
            }
        }
        let labels_for = (mirror::edited_game_type(), desk.text_rev());
        let labels_changed = index_changed
            || markers_changed
            || self.labels_for != Some(labels_for)
            || (layers_changed
                && self.layers.as_ref().is_none_or(|old| {
                    old.function != layers.function || old.all_labels != layers.all_labels
                }));
        if labels_changed {
            self.labels = mirror::label_sources(desk, &self.index);
            self.labels_for = Some(labels_for);
        }
        // Include orientation, lens, orthographic span and actual target size:
        // any of them can move a dot into the neighbouring screen cell.
        let view = (*camera, size, hover);
        let pointer_changed = index_changed
            || markers_changed
            || mask_changed(&[LayerId::Objects, LayerId::Live])
            || self.view.is_none_or(|(c, s, _)| c != *camera || s != size);
        // The outliner's filter draws the rows it names filtered in. No paired
        // game reports its live areas yet, so none draws active.
        let mut marks_changed = false;
        if index_changed || self.filter.as_deref() != Some(desk.filter()) {
            let marks = Marks {
                filtered: gameplay::filtered(desk, &self.index),
                active: BTreeSet::new(),
            };
            let projected = self.projected.get_or_insert_with(Projected::default);
            marks_changed = projected.marks != marks;
            projected.marks = marks;
            self.filter = Some(desk.filter().to_owned());
        }
        let projected = self.projected.get_or_insert_with(Projected::default);
        // Without the map's shader the boundaries stand as a plain glow.
        let dress = AreaDress { style: layers.area_style, strips: vp.has_hill_look() };
        let dress_changed = projected.dress != dress;
        projected.dress = dress;
        let projection_changed = pointer_changed
            || palette_changed
            || marks_changed
            || dress_changed
            || self.view != Some(view);
        if projection_changed {
            projected.repack(
                &self.index,
                &self.palette,
                camera,
                size,
                &session.selection(),
                session.selected_volume(),
                hover,
            );
            vp.set_gameplay(device, queue, &projected.batches);
            self.view = Some(view);
        }
        if (projection_changed || labels_changed || mask_changed(&[LayerId::Structure]))
            && let Some(projected) = &self.projected
        {
            let wall = if layers.visible(LayerId::Structure) {
                session.world().0
            } else {
                &[]
            };
            mirror::update_labels(&mut self.labels, camera.eye(), wall, projected);
        }
        self.markers_rev = Some(session.markers_rev());
        if linked_changed {
            self.linked.clone_from(linked);
        }
        if layers_changed {
            self.layers = Some(layers.clone());
            vp.set_layers(layers);
        }
        pointer_changed
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::app::{Action, App, tag_doc::TAG_READS};
    use crate::play::testing::Temp;
    use crate::viewport::COLLISION_UPLOADS;

    /// A map with no hill shader keeps the hills' plain look and says why
    /// in `view.stats`' `hill_look`; nothing is said before a read.
    #[test]
    fn a_map_without_the_hill_shader_says_why_in_the_stats() {
        let temp = Temp::new("hill-look-stats");
        let map = temp.0.join("collision.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_collision()).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        assert_eq!(app.hill_look_stats(), serde_json::Value::Null);
        let (look, read) = hill_look(&app, true);
        assert!(look.is_none());
        app.record_hill_look(app.shown_map_name().map(str::to_owned), read);
        let stats = app.hill_look_stats();
        assert_eq!(stats["loaded"], false, "{stats}");
        assert!(stats["shader"].is_null(), "{stats}");
        assert!(stats["error"].as_str().is_some_and(|e| !e.is_empty()), "{stats}");
        assert_eq!(stats["strip_vertices"], 0);
    }

    #[test]
    fn camera_motion_repacks_without_tag_reads_or_collision_uploads() {
        let temp = Temp::new("go3-camera-uploads");
        let map = temp.0.join("collision.map");
        std::fs::write(&map, scenario_edit::fixture::fixture_with_collision()).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(map));
        // The window's frame sync loads the tag document before drawing.
        // This fixture calls the placement cache directly.
        app.sync_tags();
        assert!(app.tags.is_open(), "fixture tags: {:?}", app.tags.error);
        app.layers.set(LayerId::LevelCollision, true);
        let Ok(gpu) = gfx::GfxContext::headless() else {
            return;
        };
        let mut vp = Viewport::new(&gpu.device);
        let mut cache = Placements::default();
        let mut camera = Camera {
            target: [0.0, -1.0, -2.0],
            distance: 6.0,
            ..Default::default()
        };
        let linked = BTreeSet::new();
        let size = [320, 240];
        let costs = || (TAG_READS.get(), COLLISION_UPLOADS.get());
        let initial = costs();
        cache.sync(
            &mut vp,
            &gpu.device,
            &gpu.queue,
            &app.desk(),
            Some(&app),
            &linked,
            &camera,
            size,
            None,
            true,
        );
        let warm = costs();
        assert!(warm.0 > initial.0, "warming the palette must read tag bytes");
        assert!(warm.1 > initial.1, "warming the world must upload collision");
        let writes = vp.gameplay_stats().uploads;
        camera.distance = 80.0;
        assert!(cache.sync(
            &mut vp,
            &gpu.device,
            &gpu.queue,
            &app.desk(),
            Some(&app),
            &linked,
            &camera,
            size,
            None,
            false
        ));
        assert!(vp.gameplay_stats().uploads > writes);
        assert_eq!(costs(), warm);
        let steady = vp.gameplay_stats().uploads;
        assert!(!cache.sync(
            &mut vp,
            &gpu.device,
            &gpu.queue,
            &app.desk(),
            Some(&app),
            &linked,
            &camera,
            size,
            None,
            false
        ));
        assert_eq!(vp.gameplay_stats().uploads, steady);
        assert_eq!(costs(), warm);
    }
}
