//! Studio's marks over the game's picture in Play
//! (docs/apps/studio/game-view.md, "Studio's marks over the picture"): the
//! placements' captions, drawn with the camera the game drew the picture
//! from (`play::camera::Pose::camera`, the editor lens), and hidden where
//! the level stands between the eye and the placement.
//!
//! The captions are the Draft's (`mirror::label_sources`), made on the
//! CPU alone: the game's picture has no viewport of its own on the GPU. The
//! depth test is the Draft's too (`mirror::update_labels`): a ray from
//! the eye to each caption's anchor against the level's triangles, at
//! most `OCCLUSION_RAYS` rays, again only when the camera, the picture's
//! size or the placements change. No depth crosses from the game.
//!
//! The placements' markers and volumes are the Draft's too: the
//! gameplay batches `scenario_edit` packs for the picture's camera
//! (`Projected::batches`: the glyph and fill triangles, the wire
//! segments), projected here to screen triangles and lines and drawn
//! through ImGui's draw list. They are made again only when the camera,
//! the picture's size or the placements change, into the same memory, so
//! the picture owns no GPU resource and a camera move allocates nothing
//! for them once the buffers are grown.
//!
//! Depth: the level's triangles are rasterised on the CPU from the
//! picture's camera at a small size (`picture_depth::Depth`), and a
//! marker, a stretch of wire or a caption the level stands in front of is
//! left out, as the Draft's depth test leaves it out. The captions
//! show for the selection, a map annotation and the pointer only
//! ([`mirror::update_picture_labels`]).
//!
//! The picture is clean until marks are asked for: a kind's markers draw
//! while Show marks it (`Layers::marked`), while the Outliner's row of it is
//! open and picked or a tool places it ([`Focus`]), and one marker while it
//! is selected or under the pointer, or while the picture has no model of what
//! it is of (`ViewportView::unseen`). Respawn pads wait for hover or Show.
//! The selected item's shape draws separately. The rest are quiet: no shape, dot,
//! count or caption, but still hovered and picked (`Projected::keep_targets`).

use std::collections::BTreeSet;
use std::sync::Arc;

use dear_imgui_rs::Ui;
use scenario_edit::{BlockKind, Stood};
use scenario_edit::gameplay_view::{Annotation, AreaDress, Projected, Shape, Target, pack_selection_dressed};
use scenario_edit::gameplay_view::Batches;
use scenario_edit::geometry::{self, Camera, Tri, transform};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::game_markers::Palette;

use super::desk::Desk;
use super::picture_depth::Depth;
use super::placement_outline::Outlines;
use super::{gameplay, mirror};
use agent_proto::editor::PlacementGeometry;

use super::placed::{self, Placed};
use super::world_marks::Marks;
use crate::ui::kit::{layout::Area, marks::Over, overlay, tokens::{size, space}, words};

/// Paint a tool's readout with the same glass chip as other picture marks.
/// Keep its visible text in the overlay audit and let hover read a cut line.
pub(super) fn tool_readout(ui: &Ui, picture: Area, at: [f32; 2], text: &str, ink: [f32; 4]) {
    let room = picture.width() - 2.0 * (space::ICON + space::WORD);
    if room <= 1.0 || picture.height() < size::TOOL + 2.0 * space::ICON || !at.iter().all(|v| v.is_finite()) {
        return;
    }
    let shown = overlay::fit_text(ui, text, room - 1.0);
    if shown.is_empty() {
        return;
    }
    let resume = ui.cursor_screen_pos();
    Over::new(picture.corners().0, picture.size()).chip(ui, at, &shown, ink);
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos(resume);
    let [width, height] = ui.calc_text_size(&shown);
    overlay::record_overlay(&shown, [x + space::WORD, words::text_top(ui, y, size::TOOL)], [width, height]);
    if shown != text {
        let [mx, my] = ui.io().mouse_pos();
        if (x..=x + width.ceil() + 2.0 * space::WORD).contains(&mx) && (y..=y + size::TOOL).contains(&my) {
            ui.tooltip_text(text);
        }
    }
}

/// What the captions were made for: the placements' revision, the layers,
/// and the game type and map text they name.
type Built = (u64, Layers, (Option<variants::GameType>, u64));

/// What is being worked on, whose marks draw without Show
/// (docs/apps/studio/game-view.md, "Studio's marks over the picture").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Focus {
    /// The kind whose row is picked in the Outliner and the kind the armed
    /// tool places.
    pub kinds: BTreeSet<BlockKind>,
    /// The volumes, by their row or the trigger volume tool.
    pub volumes: bool,
    /// The only volume whose outline and caption are shown during isolation.
    pub isolated_volume: Option<usize>,
    /// The volume whose working outline is drawn by the face handles.
    pub preview_volume: Option<usize>,
    /// The placements that the picture has no model of.
    pub unseen: Arc<BTreeSet<(BlockKind, usize)>>,
    /// What the pointer is over.
    pub hover: Option<Target>,
    pub live_hover: Option<u32>,
    pub surface_outline: bool,
}

#[derive(Default)]
pub(crate) struct PictureMarks {
    sources: gameplay::Sources,
    source_rev: Option<(u64, u64)>,
    palette: Palette,
    tags_rev: Option<u64>,
    built: Option<Built>,
    index: Vec<Annotation>,
    /// The part of `index` that is drawn, and the kinds it was made for.
    drawn: Vec<Annotation>,
    drawn_ids: BTreeSet<Target>,
    focus: Focus,
    built_volume_focus: (bool, Option<usize>, Option<usize>),
    built_kinds: BTreeSet<BlockKind>,
    /// The quiet marker under the pointer `drawn` was made with.
    drawn_hover: Option<Target>,
    /// The placements with no model it was made with.
    drawn_unseen: Arc<BTreeSet<(BlockKind, usize)>>,
    labels: Vec<mirror::Label>,
    projected: Projected,
    view: Option<(Camera, [u32; 2])>,
    prims: Vec<Prim>,
    /// Selected and pointed placements, independent of the respawn layer.
    outlines: Outlines,
    live_scene: Option<Arc<mirror::Scene>>,
    /// The level's depth from the picture's camera, made with `view`.
    depth: Depth,
    /// The world revision and the structure's visibility `depth` was made for.
    depth_for: Option<(u64, u64, bool)>,
    /// The game draws the markers and volumes (`play::presence::placements`):
    /// no prims are made, and no depth is rasterised.
    game_draws: bool,
    /// Whether `prims` and `projected` were last made for a game that draws.
    made_for_game: bool,
    /// The placements' markers in world space, for the game to draw.
    placed: Option<Arc<Placed>>,
    /// The selection and the selected volume `placed` was packed for.
    placed_for: Option<(Vec<(BlockKind, usize)>, Option<usize>)>,
    /// The placements' geometry alone, as last packed.
    base: PlacementGeometry,
    /// The overlays' marks in world space (`viewport::world_marks`), sent
    /// in the same entry; `extras_dirty` when they changed since `placed`.
    extras: PlacementGeometry,
    extras_dirty: bool,
    next_rev: u64,
    /// The marks of the overlays that draw none themselves, while no game
    /// draws them, and their shapes seen from the camera.
    unshown: Vec<Marks>,
    unshown_prims: Vec<Prim>,
    /// The faces of the structures the map is not built with yet, which hide
    /// what is behind them as the level does.
    standing: Vec<Tri>,
    standing_for: Vec<(u32, [u32; 4], usize)>,
}

/// One screen-space shape of the markers and volumes, in points from the
/// picture's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Prim {
    /// A filled triangle and its straight-alpha colour.
    Tri([[f32; 2]; 3], [f32; 4]),
    /// A line, its colour and its width in points.
    Line([f32; 2], [f32; 2], [f32; 4], f32),
}

/// Nearer than this (clip w, world units in front of the eye) a point is
/// behind the lens.
const NEAR_W: f32 = 0.01;

/// A wire is tested against the depth in pieces at most this long on
/// screen (points), so a volume's edge hides where a wall crosses it.
const WIRE_PIECE: f32 = 12.0;

/// How strongly X-ray draws what the level hides, as the Draft does
/// (`scenario_edit::render::gameplay_batches`).
const XRAY: f32 = 0.25;

/// Projects the gameplay `batches` seen from `camera` into a picture
/// `size` points across, as the GPU draws them in the Draft: fills,
/// then wires, then glyphs (grown with distance, `geometry::glyph_scale`).
/// A wire crossing the lens plane is cut there; a triangle behind it is
/// left out. With the level's `depth` from the same camera, a glyph whose
/// centre, a fill whose corners and centre, and a piece of wire whose
/// middle the level stands in front of are left out. With `hidden`
/// above 0 (X-ray) they are drawn at that share of their strength instead.
/// `out` is replaced.
pub(crate) fn project_batches(out: &mut Vec<Prim>, batches: &Batches, camera: &Camera, size: [f32; 2], depth: Option<&Depth>, hidden: f32) {
    out.clear();
    let m = camera.view_proj(size[0] / size[1].max(1.0));
    let eye = camera.eye();
    let point = |c: [f32; 4]| [(c[0] / c[3] + 1.0) * 0.5 * size[0], (1.0 - c[1] / c[3]) * 0.5 * size[1]];
    let seen = |c: [f32; 4]| depth.is_none_or(|d| d.visible_clip(c));
    let tris = |out: &mut Vec<Prim>, v: &[scenario_edit::marker_view::Vertex], whole: bool| {
        for t in v.chunks_exact(3) {
            let clip: [[f32; 4]; 3] = std::array::from_fn(|n| {
                let v = &t[n];
                let k = geometry::glyph_scale(eye, v.center);
                let p: [f32; 3] = std::array::from_fn(|i| v.center[i] + (v.position[i] - v.center[i]) * k);
                transform(&m, [p[0], p[1], p[2], 1.0])
            });
            if clip.iter().any(|c| c[3] < NEAR_W) {
                continue;
            }
            let mid: [f32; 4] = std::array::from_fn(|i| (clip[0][i] + clip[1][i] + clip[2][i]) / 3.0);
            // A glyph is one mark: its centre decides. A fill (a volume's
            // face) fades by how much of it is in front.
            let shown = if whole {
                if seen(mid) { 1.0 } else { hidden }
            } else {
                let front = clip.iter().chain([&mid]).filter(|c| seen(**c)).count() as f32 / 4.0;
                front + (1.0 - front) * hidden
            };
            if shown <= 0.0 {
                continue;
            }
            let (a, b, c) = (point(clip[0]), point(clip[1]), point(clip[2]));
            let color = [t[0].color[0], t[0].color[1], t[0].color[2], t[0].alpha * shown];
            if [a, b, c].iter().flatten().all(|v| v.is_finite()) {
                out.push(Prim::Tri([a, b, c], color));
            }
        }
    };
    tris(out, &batches.fills, false);
    for w in &batches.wires {
        let mut a = transform(&m, [w.a[0], w.a[1], w.a[2], 1.0]);
        let mut b = transform(&m, [w.b[0], w.b[1], w.b[2], 1.0]);
        if a[3] < NEAR_W && b[3] < NEAR_W {
            continue;
        }
        let (full_a, full_b) = (a, b);
        if a[3] < NEAR_W {
            let t = (NEAR_W - a[3]) / (full_b[3] - a[3]);
            a = std::array::from_fn(|i| a[i] + (full_b[i] - a[i]) * t);
        }
        if b[3] < NEAR_W {
            let t = (NEAR_W - b[3]) / (full_a[3] - b[3]);
            b = std::array::from_fn(|i| b[i] + (full_a[i] - b[i]) * t);
        }
        let (p, q) = (point(a), point(b));
        if ![p, q].iter().flatten().all(|v| v.is_finite()) {
            continue;
        }
        let width = w.width().max(1.0);
        let Some(_) = depth else {
            out.push(Prim::Line(p, q, w.color, width));
            continue;
        };
        // In clip space the pieces stay straight on screen; each is kept
        // when its middle is in front of the level.
        let pieces = ((p[0] - q[0]).hypot(p[1] - q[1]) / WIRE_PIECE).ceil().clamp(1.0, 64.0) as usize;
        let at = |t: f32| -> [f32; 4] { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
        for k in 0..pieces {
            let (t0, t1) = (k as f32 / pieces as f32, (k + 1) as f32 / pieces as f32);
            let shown = if seen(at((t0 + t1) * 0.5)) { 1.0 } else { hidden };
            if shown <= 0.0 {
                continue;
            }
            let [r, g, b, alpha] = w.color;
            out.push(Prim::Line(point(at(t0)), point(at(t1)), [r, g, b, alpha * shown], width));
        }
    }
    tris(out, &batches.glyphs, true);
}

/// Draws `prims` at `rect` (x, y, w, h in points), clipped to it.
fn draw_prims(ui: &dear_imgui_rs::Ui, rect: [f32; 4], prims: &[Prim]) {
    let [x, y, w, h] = rect;
    let at = |p: [f32; 2]| [x + p[0], y + p[1]];
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
    for prim in prims {
        match *prim {
            Prim::Tri([a, b, c], color) => list.add_triangle(at(a), at(b), at(c), color).filled(true).build(),
            Prim::Line(a, b, color, width) => list.add_line(at(a), at(b), color).thickness(width).build(),
        }
    }
}

impl PictureMarks {
    /// Draws the markers and volumes over the picture at `rect`.
    pub(crate) fn draw(&mut self, ui: &dear_imgui_rs::Ui, desk: &Desk<'_>, camera: &Camera, rect: [f32; 4], labelled: bool) -> Vec<[f32; 4]> {
        self.draw_geometry(ui, desk, camera, rect);
        mirror::draw_labels(ui, camera, rect, &self.labels, labelled, &[])
    }

    pub(super) fn draw_geometry(&mut self, ui: &dear_imgui_rs::Ui, desk: &Desk<'_>, camera: &Camera, rect: [f32; 4]) {
        let size = [rect[2].max(1.0) as u32, rect[3].max(1.0) as u32];
        self.refresh(desk, camera, size);
        // The game draws them while it holds them: `prims` is then empty.
        self.project_unshown(desk, camera, [rect[2].max(1.0), rect[3].max(1.0)]);
        draw_prims(ui, rect, &self.unshown_prims);
        draw_prims(ui, rect, &self.prims);
        self.outlines.draw(ui, rect);
    }

    /// Whether the game draws the markers and volumes
    /// (`Published::drawn_by_game`). While it does, [`Self::refresh`] makes
    /// no screen shapes and no depth: it still packs the pick targets and
    /// the captions.
    pub(crate) fn set_game_draws(&mut self, on: bool) {
        self.game_draws = on;
    }

    /// What is being worked on this frame ([`Focus`]).
    pub(super) fn set_live_scene(&mut self, live: Arc<mirror::Scene>) {
        self.live_scene = Some(live);
    }

    pub(crate) fn set_focus(&mut self, focus: Focus) {
        self.focus = focus;
    }

    /// Whether `a`'s marks draw, the pointer aside.
    fn asked_for(&self, a: &Annotation, layers: &Layers, selected: &(Vec<(BlockKind, usize)>, Option<usize>)) -> bool {
        // A selected item already has a silhouette. Its spawn pad and
        // timer only appear on hover or when their layer is marked.
        if matches!(a.target, Target::Placement(BlockKind::NetgameEquipment, _)) {
            return layers.marked(LayerId::NetgameItems);
        }
        layers.marked(a.layer())
            || matches!(a.layer(), LayerId::Volume(_))
            || a.members.iter().any(|m| self.focus.kinds.contains(&m.0) || self.focus.unseen.contains(m) || selected.0.contains(m))
            || a.volume.is_some_and(|v| selected.1 == Some(v))
            // The spawn zones go with the starting locations' row.
            || (matches!(a.target, Target::SpawnZone(_))
                && self.focus.kinds.contains(&BlockKind::StartingLocations))
    }

    /// The overlays' marks in world space (`viewport::world_marks::collect`)
    /// the game draws with the placements. Only a change from the last ones
    /// makes a new revision (at the next [`Self::refresh`]).
    pub(crate) fn set_extras(&mut self, extras: PlacementGeometry) {
        if self.extras != extras {
            self.extras = extras;
            self.extras_dirty = true;
        }
    }

    /// The marks Studio draws because no game does and their overlays do not:
    /// none while a game draws them.
    pub(crate) fn set_unshown(&mut self, marks: Vec<Marks>) {
        self.unshown = marks;
    }

    fn project_unshown(&mut self, desk: &Desk<'_>, camera: &Camera, size: [f32; 2]) {
        self.unshown_prims.clear();
        let hidden = if desk.layers.xray { XRAY } else { 0.0 };
        let mut some = Vec::new();
        for marks in &self.unshown {
            project_batches(&mut some, marks.batches(), camera, size, Some(&self.depth), hidden);
            self.unshown_prims.append(&mut some);
        }
    }

    /// Takes in the structures the map is not built with. True when they are
    /// others, or stand elsewhere.
    fn follow_standing(&mut self, desk: &Desk<'_>) -> bool {
        let shown = || desk.session.stood().iter().filter(|s| !desk.forge_mode && !desk.standing.is_built(s));
        let key = |s: &Stood| {
            let [x, y, z] = s.position;
            (s.id, [x, y, z, s.yaw].map(f32::to_bits), Arc::as_ptr(&s.faces) as usize)
        };
        if shown().map(key).eq(self.standing_for.iter().copied()) {
            return false;
        }
        self.standing_for = shown().map(key).collect();
        self.standing = shown()
            .flat_map(|s| s.faces.iter().map(|face| face.map(|p| s.point(p))))
            .map(|p| Tri { p, n: geometry::normalize(geometry::cross(geometry::sub(p[1], p[0]), geometry::sub(p[2], p[0]))) })
            .collect();
        true
    }

    /// The placements' markers in world space, as of the last refresh, for
    /// `play::presence` to send the game. Their revision changes only when
    /// the placements, the layers, the selection or the palette do.
    pub(crate) fn placed(&self) -> Option<&Arc<Placed>> {
        self.placed.as_ref()
    }

    /// Makes the captions again when the placements, the layers or the
    /// game type changed, and tests them against the level again when the
    /// camera or the picture's `size` (points) changed.
    pub(crate) fn refresh(&mut self, desk: &Desk<'_>, camera: &Camera, size: [u32; 2]) {
        let session = desk.session;
        let source_rev = (session.world_rev(), session.placement_rev());
        let sources_changed = self.source_rev != Some(source_rev);
        if sources_changed {
            self.sources = gameplay::Sources::read(session);
            self.source_rev = Some(source_rev);
        }
        let palette_changed = self.tags_rev != Some(desk.tags_rev());
        if palette_changed {
            self.palette = desk.palette();
            self.tags_rev = Some(desk.tags_rev());
        }
        // Compared in place: the layers are cloned only when they changed.
        let markers_rev = session.markers_rev();
        let text = (mirror::edited_game_type(), desk.text_rev());
        let volume_focus = (self.focus.volumes, self.focus.isolated_volume, self.focus.preview_volume);
        let focus_changed = self.built_volume_focus != volume_focus || self.built_kinds != self.focus.kinds;
        let rebuilt = sources_changed
            || focus_changed
            || !matches!(&self.built, Some((rev, layers, t)) if *rev == markers_rev && *layers == *desk.layers && *t == text);
        if rebuilt {
            // The volumes' row or tool shows their layers while it is up.
            let shown = self.focus.volumes.then(|| {
                let mut layers = desk.layers.clone();
                for id in LayerId::VOLUMES {
                    layers.set(id, true);
                }
                layers
            });
            self.index = self.sources.index(session.markers(), shown.as_ref().unwrap_or(desk.layers), &BTreeSet::new());
            let (_, isolated, preview) = volume_focus;
            self.index.retain(|a| a.volume.is_none_or(|i| {
                isolated.is_none_or(|selected| selected == i) && preview != Some(i)
            }));
            self.built_volume_focus = volume_focus;
            self.built_kinds.clone_from(&self.focus.kinds);
            self.labels = mirror::label_sources(desk, &self.index);
            self.built = Some((markers_rev, desk.layers.clone(), text));
        }
        // The markers the game draws, in world space: made again only when
        // the placements, the layers, the selection or the palette change,
        // never for a camera move.
        let selection = (session.selection(), session.selected_volume());
        let selection_changed = self.placed_for.as_ref() != Some(&selection);
        let hover = self.focus.hover.filter(|&h| self.index.iter().any(|a| a.covers(h)));
        // ImGui's draw list does not bind the map's shader: there a
        // boundary's strip is its plain glow. The game draws the strip.
        let dress = AreaDress { style: desk.layers.area_style, strips: false };
        self.projected.dress = dress;
        let base_stale = rebuilt || palette_changed || selection_changed || self.drawn_hover != hover || self.drawn_unseen != self.focus.unseen;
        if base_stale {
            self.drawn = self
                .index
                .iter()
                .filter(|a| self.asked_for(a, desk.layers, &selection) || hover.is_some_and(|h| a.covers(h)))
                .cloned()
                .collect();
            for a in &mut self.drawn {
                // One with no mesh here to trace keeps its box.
                let boxed = matches!(&a.shape, Shape::Bounds { marker, .. } if !session.native_loaded() && session.late_box(marker).is_some());
                if !boxed && matches!(a.target, Target::Placement(b, _) if b != BlockKind::Decals)
                    && (a.members.iter().any(|m| selection.0.contains(m))
                        || hover.is_some_and(|h| a.covers(h)))
                {
                    a.use_outline();
                }
            }
            self.drawn_ids = self.drawn.iter().map(|a| a.target).collect();
            self.drawn_hover = hover;
            self.drawn_unseen = Arc::clone(&self.focus.unseen);
            let batches = pack_selection_dressed(
                &self.drawn,
                &self.palette,
                AreaDress { strips: true, ..dress },
                &selection.0,
                selection.1,
                hover,
            );
            self.base = placed::pack(&batches);
        }
        // The overlays' marks ride in the same entry: a new revision only
        // when they or the placements' geometry changed.
        if base_stale || self.extras_dirty || self.placed.is_none() {
            self.next_rev += 1;
            self.placed =
                Some(Arc::new(Placed { rev: self.next_rev, geometry: placed::merge(&self.base, &self.extras) }));
            self.extras_dirty = false;
        }
        let structure = desk.layers.visible(LayerId::Structure);
        let depth_for = (session.world_rev(), session.art_rev(), structure);
        let moved = self.view != Some((*camera, size));
        // Keep depth when Studio draws the markers or a tool needs to
        // distinguish visible and hidden selection ink.
        let needs_depth = !self.game_draws
            || desk.areas.mode == crate::app::bsp_areas::AreaMode::Geometry
            || super::bsp_area::bsp_tab(desk)
            || desk.encounters_open()
            || desk.bsp.whole.is_some()
            || desk.surgery.instance.is_some()
            || super::geometry_tool::editing_mesh(desk)
            || desk.creatures.on
            || desk.session.selected_stood().is_some()
            || desk.level_tab == Some(crate::app::level_tab::LevelTab::Lighting)
            || self.focus.surface_outline;
        let stands = self.follow_standing(desk);
        let depth_stale = needs_depth && (stands || self.depth_for != Some(depth_for));
        if !needs_depth {
            if self.depth_for.take().is_some() {
                self.depth = Depth::default();
            }
        } else if moved || depth_stale {
            let wall = if structure { session.world().0 } else { &[] };
            let aspect = size[0] as f32 / size[1].max(1) as f32;
            if self.standing.is_empty() {
                self.depth.redraw(wall, camera, aspect);
            } else {
                self.depth.redraw(&[wall, &self.standing].concat(), camera, aspect);
            }
            self.depth_for = Some(depth_for);
        }
        let depth_changed = depth_stale || self.made_for_game != self.game_draws;
        self.outlines.refresh(
            desk, camera, size, &selection.0, self.focus.hover, self.live_scene.as_deref(),
            self.focus.live_hover, &self.index, &self.palette,
        );
        if base_stale || moved || depth_changed {
            // The pick targets, clusters and captions are the camera's, so
            // they stay Studio's (`projected`, `labels`).
            if self.game_draws {
                self.projected.repack_targets(&self.drawn, &self.palette, camera, size, &selection.0, selection.1, hover);
                self.prims.clear();
            } else {
                self.projected.repack(&self.drawn, &self.palette, camera, size, &selection.0, selection.1, hover);
                let points = size.map(|n| n as f32);
                let hidden = if desk.layers.xray { XRAY } else { 0.0 };
                project_batches(&mut self.prims, &self.projected.batches, camera, points, Some(&self.depth), hidden);
            }
            // The quiet ones stay under the pointer.
            self.projected.keep_targets(&self.index, camera, size);
            let drawn = &self.drawn_ids;
            mirror::update_picture_labels(
                &mut self.labels,
                &self.projected,
                (!desk.layers.xray).then_some(&self.depth),
                desk.layers.all_labels,
                |t| drawn.contains(&t),
                hover,
            );
            self.view = Some((*camera, size));
            self.made_for_game = self.game_draws;
        }
        if selection_changed {
            self.placed_for = Some(selection);
        }
    }

    /// Cached structure depth at the picture camera.
    pub(super) fn depth(&self) -> &Depth {
        &self.depth
    }

    /// The placement pick targets, clusters and markers at the picture camera.
    pub(crate) fn projected(&self) -> &Projected {
        &self.projected
    }

    /// The markers and volumes as last made, for the tests.
    #[cfg(test)]
    pub(crate) fn prims(&self) -> &[Prim] {
        &self.prims
    }

    /// The targets whose marks draw, including any revealed by hover.
    pub(crate) fn drawn(&self) -> &BTreeSet<Target> {
        &self.drawn_ids
    }

    /// The placements as last indexed.
    pub(crate) fn index(&self) -> &[Annotation] {
        &self.index
    }

    pub(super) fn palette(&self) -> &Palette {
        &self.palette
    }

    /// The captions as last made: the selection's label names it as its
    /// caption does.
    pub(crate) fn labels(&self) -> &[mirror::Label] {
        &self.labels
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use scenario_edit::gameplay_view::Wire;
    use scenario_edit::marker_view::Vertex;

    use super::*;

    fn camera() -> Camera {
        Camera { distance: 10.0, ..Camera::default() }
    }

    fn project(batches: &Batches, camera: &Camera) -> Vec<Prim> {
        let mut prims = Vec::new();
        project_batches(&mut prims, batches, camera, [640.0, 480.0], None, 0.0);
        prims
    }

    #[test]
    fn selection_alone_leaves_the_respawn_pad_quiet_and_pickable() {
        let mut app = crate::App::new();
        let kind = BlockKind::NetgameEquipment;
        let target = Target::Placement(kind, 0);
        let camera = camera();
        let marker = geometry::Marker {
            block: kind,
            index: 0,
            position: camera.target,
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        };
        app.session.open_reference(scenario_edit::Reference { markers: vec![marker], ..Default::default() });
        app.session.select(Some((kind, 0)));
        let mut picture = PictureMarks::default();
        for game in [false, true] {
            picture.set_game_draws(game);
            for (hover, marked) in [(None, false), (Some(target), false), (None, false), (None, true)] {
                app.layers.set_mark(LayerId::NetgameItems, marked);
                picture.set_focus(Focus { hover, ..Default::default() });
                picture.refresh(&app.desk(), &camera, [640, 480]);
                assert!(picture.projected().glyph_visible(target));
                assert_eq!(picture.drawn().contains(&target), hover.is_some() || marked);
            }
        }
    }

    /// The shapes are made over the last ones, in the same memory.
    #[test]
    fn a_new_projection_replaces_the_last_in_its_memory() {
        let cam = camera();
        let wire = Wire::new(cam.target, geometry::add(cam.target, [0.0, 0.0, 1.0]), [1.0; 3], 1.0, 2.0);
        let mut batches = Batches { wires: vec![wire; 4], ..Batches::default() };
        let mut prims = project(&batches, &cam);
        let memory = prims.as_ptr();
        batches.wires.truncate(1);
        project_batches(&mut prims, &batches, &cam, [640.0, 480.0], None, 0.0);
        assert_eq!(prims, project(&batches, &cam));
        assert_eq!((prims.len(), prims.as_ptr()), (1, memory));
    }

    /// A wire in front of the eye is a line; one wholly behind it is
    /// left out; one crossing the lens plane is cut at it.
    #[test]
    fn wires_project_to_lines_and_stop_at_the_lens() {
        let cam = camera();
        let behind = geometry::add(cam.eye(), geometry::scale(geometry::sub(cam.eye(), cam.target), 2.0));
        let batches = Batches {
            wires: vec![
                Wire::new(cam.target, geometry::add(cam.target, [0.0, 0.0, 1.0]), [1.0; 3], 1.0, 2.0),
                Wire::new(behind, geometry::add(behind, [0.0, 0.0, 1.0]), [1.0; 3], 1.0, 2.0),
                Wire::new(cam.target, behind, [1.0; 3], 1.0, 2.0),
            ],
            ..Batches::default()
        };
        let prims = project(&batches, &cam);
        assert_eq!(prims.len(), 2, "{prims:?}");
        assert!(prims.iter().all(|p| matches!(p, Prim::Line(a, b, _, w) if *w == 2.0 && a.iter().chain(b).all(|v| v.is_finite()))));
    }

    /// A triangle in front of the eye is a filled triangle with the
    /// vertex's colour and alpha; one behind it is left out.
    #[test]
    fn glyph_triangles_project_to_filled_triangles() {
        let cam = camera();
        let vertex = |at: [f32; 3]| Vertex { position: at, normal: [0.0, 0.0, 1.0], color: [1.0, 0.5, 0.0], alpha: 0.5, center: at };
        let t = cam.target;
        let batches = Batches {
            glyphs: vec![vertex(t), vertex(geometry::add(t, [1.0, 0.0, 0.0])), vertex(geometry::add(t, [0.0, 0.0, 1.0]))],
            ..Batches::default()
        };
        let prims = project(&batches, &cam);
        assert!(matches!(prims.as_slice(), [Prim::Tri(_, [r, g, _, a])] if *r == 1.0 && *g == 0.5 && *a == 0.5), "{prims:?}");
        let behind = geometry::add(cam.eye(), geometry::sub(cam.eye(), t));
        let batches = Batches { glyphs: vec![vertex(behind); 3], ..Batches::default() };
        assert!(project(&batches, &cam).is_empty());
    }

    /// What stands behind a wall is left out, and with X-ray it is drawn
    /// at a quarter of its strength.
    #[test]
    fn xray_draws_what_a_wall_hides_at_a_quarter() {
        let cam = camera();
        let (eye, [ahead, right, up]) = (cam.eye(), cam.basis());
        // Halfway to the target, across the whole view.
        let at = |x: f32, y: f32| -> [f32; 3] { std::array::from_fn(|i| eye[i] + ahead[i] * 5.0 + right[i] * x + up[i] * y) };
        let wall = geometry::Tri { p: [at(-90.0, -90.0), at(90.0, -90.0), at(0.0, 90.0)], n: ahead.map(|v| -v) };
        let depth = Depth::draw(&[wall], &cam, 640.0 / 480.0);
        let t = cam.target;
        let vertex = |at: [f32; 3]| Vertex { position: at, normal: [0.0, 0.0, 1.0], color: [1.0, 0.5, 0.0], alpha: 0.8, center: t };
        let batches = Batches {
            wires: vec![Wire::new(t, geometry::add(t, [0.0, 0.0, 0.1]), [1.0; 3], 1.0, 2.0)],
            glyphs: vec![vertex(t), vertex(geometry::add(t, [0.1, 0.0, 0.0])), vertex(geometry::add(t, [0.0, 0.0, 0.1]))],
            ..Batches::default()
        };
        let mut prims = Vec::new();
        project_batches(&mut prims, &batches, &cam, [640.0, 480.0], Some(&depth), 0.0);
        assert!(prims.is_empty(), "{prims:?}");
        project_batches(&mut prims, &batches, &cam, [640.0, 480.0], Some(&depth), XRAY);
        let strength: Vec<f32> = prims.iter().map(|p| match p { Prim::Tri(_, c) | Prim::Line(_, _, c, _) => c[3] }).collect();
        assert_eq!(strength.len(), 2, "{prims:?}");
        assert!((strength[0] - 0.25).abs() < 1e-4 && (strength[1] - 0.2).abs() < 1e-4, "{strength:?}");
    }
}
