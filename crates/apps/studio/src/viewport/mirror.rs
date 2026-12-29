//! One interpolated sample supplies both the viewport and its snapshot.
//! Object records retain the simulation's parent-relative coordinates.
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use agent_proto::live::{Object, View};
use live_mirror::Sample;
use map::TagId;
use scenario_edit::geometry::{
    self, Bounds, Camera, Gameplay, Vec3, add, cross, dot, normalize, scale, sub, transform,
};
use scenario_edit::gameplay_view::{Annotation, Projected, Shape, Target};
use scenario_edit::layers::LayerId;
use scenario_edit::marker_view::GoalRole;
use scenario_edit::marker_view::game_markers::{Source, SpawnUse};
use scenario_edit::render::{Instance, object_light};
use scenario_edit::{BlockKind, Session};

use crate::theme;
use super::desk::Desk;
use super::stage::{Live, LiveScene};
use super::world_marks::{MARK_WIDTH, SELECTED_WIDTH};

#[derive(Clone, Copy)]
struct Pose {
    position: Vec3,
    axes: [Vec3; 3],
    scale: f32,
}

impl Pose {
    fn of(object: &Object) -> Self {
        Self {
            position: object.position,
            axes: [object.forward, cross(object.up, object.forward), object.up],
            scale: object.scale,
        }
    }

    fn direction(self, vector: Vec3) -> Vec3 {
        let [x, y, z] = self.axes;
        add(
            add(scale(x, vector[0]), scale(y, vector[1])),
            scale(z, vector[2]),
        )
    }

    fn child(self, child: Self) -> Self {
        Self {
            position: add(
                self.position,
                scale(self.direction(child.position), self.scale),
            ),
            axes: child.axes.map(|axis| self.direction(axis)),
            scale: self.scale * child.scale,
        }
    }
}

pub(crate) struct WorldPoses(HashMap<u32, Option<Pose>>);

impl WorldPoses {
    /// One camera target does not need a pose table for the whole sample.
    pub(crate) fn unit_position(sample: &Sample, unit: &Object) -> Option<Vec3> {
        let mut pose = Pose::of(unit);
        let mut next = unit.parent;
        for _ in 0..sample.objects.len() {
            let Some(id) = next else {
                return Some(pose.position);
            };
            let parent = sample.objects.iter().find(|o| o.id == id)?;
            pose = Pose::of(parent).child(pose);
            next = parent.parent;
        }
        next.is_none().then_some(pose.position)
    }

    pub(crate) fn new(sample: &Sample) -> Self {
        let by_id: HashMap<_, _> = sample.objects.iter().map(|o| (o.id, o)).collect();
        let mut poses = HashMap::<u32, Option<Pose>>::with_capacity(by_id.len());
        let mut chain = Vec::new();
        for object in &sample.objects {
            if poses.contains_key(&object.id) {
                continue;
            }
            let mut current = object;
            let mut base = loop {
                // A pending entry also breaks a cyclic parent chain.
                if let Some(base) = poses.get(&current.id) {
                    break *base;
                }
                poses.insert(current.id, None);
                let Some(parent) = current.parent else {
                    let root = Some(Pose::of(current));
                    poses.insert(current.id, root);
                    break root;
                };
                chain.push(current);
                let Some(&next) = by_id.get(&parent) else {
                    break None;
                };
                current = next;
            };
            for child in chain.drain(..).rev() {
                base = base.map(|p| p.child(Pose::of(child)));
                poses.insert(child.id, base);
            }
        }
        Self(poses)
    }

    pub(crate) fn sphere(&self, id: u32, offset: Vec3, radius: f32) -> Option<(Vec3, f32)> {
        let pose = self.0.get(&id).copied().flatten()?;
        let center = add(pose.position, scale(pose.direction(offset), pose.scale));
        let radius = radius * pose.scale.abs();
        (radius > 0.0 && radius.is_finite()).then_some((center, radius))
    }

    pub(crate) fn position(&self, id: u32) -> Option<Vec3> {
        Some(self.0.get(&id).copied().flatten()?.position)
    }
}

/// CPU picking also needs the bounds of definitions first seen in the stream.
#[derive(Debug, Default)]
pub(crate) struct ModelBounds {
    world: Option<u64>,
    entries: HashMap<TagId, Option<Bounds>>,
    bare: HashMap<TagId, Arc<LiveMesh>>,
}

impl ModelBounds {
    pub(crate) fn prepare(&mut self, session: &Session, sample: &Sample) {
        if self.world != Some(session.world_rev()) {
            self.world = Some(session.world_rev());
            self.entries.clear();
            self.bare.clear();
        }
        let mut missing = Vec::new();
        for tag in sample.objects.iter().filter_map(|o| o.tag.map(TagId)) {
            let std::collections::hash_map::Entry::Vacant(entry) = self.entries.entry(tag) else {
                continue;
            };
            // Composite placement art includes attached children. Live children
            // have their own records, so use the bare model for the parent.
            let mesh = session.scene().and_then(|s| {
                if s.composite_objects.contains(&tag) {
                    return None;
                }
                s.models.get(*s.objects.get(&tag)?)
            });
            let bounds = mesh.map(|m| m.bounds).filter(|b| !b.is_empty());
            entry.insert(bounds);
            if bounds.is_none() {
                missing.push(tag);
            }
        }
        if !missing.is_empty()
            && let Some(source) = session.source()
        {
            self.load_streamed(source, missing);
        }
    }

    fn load_streamed(&mut self, source: &scenario_edit::MapSource, tags: Vec<TagId>) {
        let Ok(mut map) = source.open() else { return };
        let Ok(ctx) = tags::object::Context::read(&mut map) else {
            return;
        };
        let Ok(local) = source.open() else { return };
        let mut files = vec![(map::ResourceFile::Local, local)];
        files.extend(
            geometry::shared_sources(source)
                .into_iter()
                .filter_map(|(kind, source)| Some((kind, source.open().ok()?))),
        );
        let mut raw = geometry::RawFiles::new(files);
        for tag in tags {
            let Some(model) = scenario_edit::scene::render_model_of(&ctx, tag) else {
                continue;
            };
            let Ok(model) = tags::model::RenderModelGeometry::read(&mut map, model, &mut raw)
            else {
                continue;
            };
            let mut mesh = LiveMesh::default();
            let mut too_large = false;
            for section in model.default_sections().into_iter().filter_map(|i| model.sections.get(i)) {
                let base = mesh.points.len() as u32;
                mesh.points.extend_from_slice(&section.vertices.positions);
                for part in section.geometry.parts.iter().filter(|p| p.is_drawn()) {
                    for [a, b, c] in section.geometry.part_triangles(part) {
                        if a == b || b == c || c == a {
                            continue;
                        }
                        let ids = [a, b, c].map(usize::from);
                        let [Some(a), Some(b), Some(c)] = ids.map(|i| section.vertices.positions.get(i)) else {
                            continue;
                        };
                        if !accepts_live_triangle(mesh.indices.len() / 3) {
                            too_large = true;
                            break;
                        }
                        for &point in [a, b, c] {
                            mesh.bounds.add(point);
                        }
                        mesh.indices.extend(ids.map(|i| base + i as u32));
                    }
                }
                if too_large {
                    break;
                }
            }
            if !too_large && !mesh.bounds.is_empty() {
                self.entries.insert(tag, Some(mesh.bounds));
                self.bare.insert(tag, Arc::new(mesh));
            }
        }
    }

    pub(crate) fn sphere(&self, tag: Option<u32>) -> (Vec3, f32) {
        self.bounds(tag)
            .map_or(([0.0; 3], geometry::MARKER_RADIUS), |b| {
                (b.center(), b.radius())
            })
    }

    fn bounds(&self, tag: Option<u32>) -> Option<Bounds> {
        self.entries.get(&TagId(tag?)).copied().flatten()
    }
}

fn accepts_live_triangle(triangles: usize) -> bool {
    triangles < scenario_edit::scene::MAX_MODEL_TRIANGLES
}

/// Drawable geometry read alongside a loose object's picking bounds. Keep
/// the indexed positions so neither picking nor drawing needs a second read.
#[derive(Debug)]
pub(super) struct LiveMesh {
    pub points: Vec<Vec3>,
    pub indices: Vec<u32>,
    pub bounds: Bounds,
}

impl Default for LiveMesh {
    fn default() -> Self {
        Self { points: Vec::new(), indices: Vec::new(), bounds: Bounds::EMPTY }
    }
}

/// The interpolator can move an object within one tick. Compare its displayed
/// transforms before reusing a scene, and release the old scene when unpaired.
#[derive(Default)]
pub(super) struct SceneCache {
    scene: std::sync::Arc<Scene>,
    inputs: Option<(u64, u64, u64, Option<u32>, u32, bool, bool)>,
    display_revision: Option<u64>,
    // Unstamped samples (e.g. an injected headless scene) compare the wire records.
    objects: Vec<Object>,
    players: Vec<agent_proto::live::Player>,
    cameras: Vec<View>,
}

impl SceneCache {
    pub(super) fn shown(&mut self, desk: &Desk<'_>, live: Option<&dyn Live>) -> (std::sync::Arc<Scene>, bool) {
        let mut changed = false;
        // Without Show's Live objects the scene still links and picks, and
        // draws only what is selected.
        let marked = desk.layers.marked(LayerId::Live);
        let live = live.filter(|_| desk.layers.visible(LayerId::Live)).and_then(|l| l.scene());
        if let Some(live) = live {
            let sample = live.sample;
            let inputs = Some((
                desk.session.world_rev(),
                desk.session.markers_rev(),
                sample.epoch,
                live.selected,
                live.linked_kinds,
                live.frustums,
                marked,
            ));
            let revision = live.revision;
            let changed_records = self.display_revision != revision
                || revision.is_none()
                    && (!super::live_records::same_records(sample, &self.objects, &self.players)
                        || sample.cameras != self.cameras);
            if self.inputs != inputs || changed_records {
                let mut scene = Scene::of(desk, &live);
                if !marked {
                    scene.quiet();
                }
                self.scene = std::sync::Arc::new(scene);
                changed = true;
                self.inputs = inputs;
                self.display_revision = revision;
                if revision.is_none() {
                    self.objects.clone_from(&sample.objects);
                    self.players.clone_from(&sample.players);
                    self.cameras.clone_from(&sample.cameras);
                }
            }
        } else if self.inputs.take().is_some() {
            self.scene = Default::default();
            changed = true;
            self.display_revision = None;
            self.objects.clear();
            self.players.clear();
            self.cameras.clear();
        }
        (self.scene.clone(), changed)
    }
}

/// The displayed transform and placement link for a game object's outline.
#[derive(Clone, Debug)]
pub(super) struct ObjectShape {
    pub id: u32,
    pub parent: Option<u32>,
    pub tag: TagId,
    pub row: Option<(BlockKind, usize)>,
    pub selected: bool,
    pub transform: Instance,
    pub mesh: Option<Arc<LiveMesh>>,
}

#[derive(Default)]
pub(crate) struct Scene {
    pub(crate) instances: Vec<(TagId, Instance)>,
    pub(super) outline_shapes: Vec<ObjectShape>,
    pub(crate) linked: BTreeSet<(BlockKind, usize)>,
    links: Vec<(Vec3, Vec3)>,
    players: Vec<Player>,
    glyphs: Vec<(Vec3, f32, bool)>,
    /// Each game view's apex and far corners ([`frustum`]).
    pub(crate) frustums: Vec<[Vec3; 5]>,
    /// The path a played recording's unit has taken
    /// ([`crate::play::recording_path`]).
    path: Vec<Vec3>,
}

/// The path of a played recording's unit.
const PATH_COLOR: [u8; 3] = [96, 220, 160];

/// How far the drawn pyramid reaches along a view, in world units, when
/// the view's far plane is further.
pub(crate) const FRUSTUM_DEPTH: f32 = 2.0;

/// A view's wire pyramid: the eye, then the corners `depth` along it
/// (top left, top right, bottom right, bottom left), from its vertical
/// field of view and viewport aspect. None for an unusable camera.
pub(crate) fn frustum(view: &View, depth: f32) -> Option<[Vec3; 5]> {
    let finite = view
        .position
        .iter()
        .chain(&view.forward)
        .chain(&view.up)
        .chain([&view.fov, &view.far])
        .all(|v| v.is_finite());
    let [top, left, bottom, right] = view.viewport.map(f32::from);
    if !finite || !(view.fov > 0.0 && view.fov < std::f32::consts::PI) || view.far <= 0.0 {
        return None;
    }
    let aspect = if right > left && bottom > top {
        (right - left) / (bottom - top)
    } else {
        4.0 / 3.0
    };
    let f = normalize(view.forward);
    let r = normalize(cross(f, view.up));
    if dot(f, f) < 0.5 || dot(r, r) < 0.5 {
        return None;
    }
    let u = cross(r, f);
    let depth = depth.min(view.far);
    let h = depth * (view.fov * 0.5).tan();
    let w = h * aspect;
    let centre = add(view.position, scale(f, depth));
    let corner = |x: f32, y: f32| add(centre, add(scale(r, x * w), scale(u, y * h)));
    Some([
        view.position,
        corner(-1.0, 1.0),
        corner(1.0, 1.0),
        corner(1.0, -1.0),
        corner(-1.0, -1.0),
    ])
}

struct Player {
    pos: Vec3,
    aim: Vec3,
    label: String,
    color: Color,
    body: f32,
    shield: f32,
}

type Color = [u8; 3];

/// One caption in the world. `base` says it draws without the pointer on
/// it: selected, of the edited game type's kinds, or All labels is on.
pub(crate) struct Label {
    position: Vec3,
    text: String,
    /// What tunes the caption (respawn time, ID, team): shown on hover.
    detail: String,
    color: Color,
    base: bool,
    selected: bool,
    target: Option<Target>,
    /// Near-tier weight, shared with the marker projection.
    alpha: f32,
    hovered: bool,
    show_detail: bool,
    /// Behind level geometry from the eye the labels were built for.
    occluded: bool,
    /// Shown while the pointer is near its anchor, as a map annotation
    /// is: the game's picture has no hover pass of its own
    /// ([`update_picture_labels`]).
    pointer_hover: bool,
}

impl Label {
    /// What tunes the caption, shown beside it on hover.
    #[cfg(test)]
    pub(crate) fn detail(&self) -> &str {
        &self.detail
    }

    fn caption(&self, detail: bool) -> String {
        if self.detail.is_empty() || !detail {
            self.text.clone()
        } else if matches!(self.target, Some(Target::Placement(BlockKind::NetgameEquipment, _))) {
            format!("{} {}", self.text, self.detail)
        } else {
            format!("{} · {}", self.text, self.detail)
        }
    }

    fn new(position: Vec3, text: String, color: Color) -> Self {
        Self {
            position,
            text,
            detail: String::new(),
            color,
            base: true,
            selected: false,
            occluded: false,
            target: None,
            alpha: 1.0,
            hovered: false,
            show_detail: false,
            pointer_hover: false,
        }
    }
}

/// A selected zone's size readout: its full lengths along its forward,
/// left and up, in world units.
pub(crate) fn zone_size([x, y, z]: Vec3) -> String {
    format!("{x:.1} × {y:.1} × {z:.1} wu")
}

/// The kinds a game type's markers are drawn for without hover.
fn relevant(game: &Gameplay, ty: Option<variants::GameType>) -> bool {
    use variants::GameType as T;
    let flag = game.flag_type;
    match ty {
        None | Some(T::Slayer) => false,
        Some(T::Script | T::Other(_)) => true,
        Some(T::Ctf) => matches!(flag, Some(0 | 1)),
        Some(T::Assault) => matches!(flag, Some(2 | 3)),
        Some(T::Oddball) => flag == Some(4),
        Some(T::King | T::Juggernaut) => game.hill().is_some(),
        Some(T::Territories) => flag == Some(10),
    }
}

/// The game type being edited. Game types are scripts, which name no fixed
/// type, so none is: every marker kind draws on hover only.
pub(crate) fn edited_game_type() -> Option<variants::GameType> {
    None
}

/// Build the captions from the same logical objects as the batches. A hull
/// has one caption at its centre, even when a different corner is selected.
pub(crate) fn label_sources(desk: &Desk<'_>, index: &[Annotation]) -> Vec<Label> {
    #[cfg(feature = "native")]
    let colour = {
        let [r, g, b, _] = theme::TEXT;
        [r, g, b].map(|c| (c * 255.0).round() as u8)
    };
    #[cfg(not(feature = "native"))]
    let mut labels: Vec<Label> = Vec::new();
    #[cfg(feature = "native")]
    let mut labels: Vec<_> = desk
        .map_text
        .labels()
        .iter()
        .map(|note| {
            let first = note.text.lines().next().unwrap_or_default();
            let mut label = Label::new(note.at, first.to_owned(), colour);
            label.detail = "Map annotation".into();
            label
        })
        .collect();
    let markers: HashMap<_, _> = desk
        .session
        .markers()
        .iter()
        .map(|m| ((m.block, m.index), m))
        .collect();
    let selection: BTreeSet<_> = desk.session.selection().into_iter().collect();
    let ty = edited_game_type();
    for a in index {
        let at = a.anchor();
        let mut label = match a.target {
            Target::Volume(i) => {
                let (Some(volumes), LayerId::Volume(kind)) = (desk.session.volumes(), a.layer())
                else {
                    continue;
                };
                // The zone's kind and name at its top centre, on hover or
                // selection; selected, its size too.
                let name = volumes.label(i);
                let zone = scenario_edit::marker_view::zone_of(kind);
                let mut label = Label::new(
                    a.label_anchor(),
                    format!("{} · {name}", zone.title()),
                    theme::volume_color(kind).map(|c| (255.0 * c).round() as u8),
                );
                label.selected = desk.session.selected_volume() == Some(i);
                let roles = volumes
                    .caption(i)
                    .strip_prefix(&name)
                    .unwrap_or_default()
                    .trim_start_matches(" · ")
                    .to_owned();
                let size = volumes
                    .triggers
                    .get(i)
                    .filter(|_| label.selected)
                    .map(|v| zone_size(v.frame.size));
                label.detail = [Some(roles), size]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                label.base = false;
                label
            }
            Target::SpawnZone(i) => {
                let zones = desk.session.scenario().map(|s| s.spawn_zones());
                let Some(zone) = zones.and_then(|z| z.zones.get(i)) else {
                    continue;
                };
                let title = match zone.spawn {
                    SpawnUse::Respawn => "Respawn zone",
                    SpawnUse::Start => "Initial spawn zone",
                };
                let text = match &zone.name {
                    Some(name) => format!("{title} · {name}"),
                    None => title.to_owned(),
                };
                let colour = theme::placement_color(BlockKind::StartingLocations, zone.team().map(i64::from));
                let mut label = Label::new(at, text, colour.map(|c| (255.0 * c).round() as u8));
                label.detail = format!("weight {}", zone.weight);
                label.base = false;
                label
            }
            Target::Placement(block, i) => {
                let Some(marker) = markers.get(&(block, i)) else {
                    continue;
                };
                let game = Gameplay::of(desk.session.scenario(), marker);
                // By its own name. Its number says nothing on the picture.
                let named = || {
                    let level = desk.session.scenario()?;
                    level.tag_name(level.object_tag(block, i)?.id).map(str::to_owned)
                };
                let text = game.label().or_else(named).unwrap_or_else(|| {
                    format!("{} [{i}]", scenario_edit::layout::block(block).label)
                });
                let mut label = Label::new(
                    at,
                    text,
                    theme::placement_color(block, game.team).map(|c| (255.0 * c).round() as u8),
                );
                label.detail = game.detail().unwrap_or_default();
                label.selected = a.members.iter().any(|m| selection.contains(m));
                label.base = relevant(&game, ty);
                if label.selected && let Some(material) = borrowed_material(desk, a) {
                    let gap = if label.detail.is_empty() { "" } else { " · " };
                    label.detail = format!("{}{gap}{material}", label.detail);
                }
                label
            }
        };
        label.target = Some(a.target);
        label.show_detail = label.selected || desk.layers.function;
        label.base |= label.selected
            || desk.layers.all_labels
            || (desk.layers.function && !label.detail.is_empty());
        labels.push(label);
    }
    labels
}

/// What a selected area's caption says of its boundary when it is not the
/// game's own for that marker, or the open map has no shader for it.
fn borrowed_material(desk: &Desk<'_>, a: &Annotation) -> Option<&'static str> {
    let Shape::Marker { placed, .. } = &a.shape else { return None };
    let boundary = placed.boundary()?;
    if placed.goal == GoalRole::Unused {
        return Some("no flag or bomb rule uses it, so the game draws no ring");
    }
    if !desk.has_hill_shader() {
        return Some("no hill shader in this map, drawn as a plain glow");
    }
    (boundary.source == Source::Nearest).then_some("drawn with the hill's boundary")
}

#[cfg(all(test, feature = "native"))]
pub(crate) fn fixture_labels(app: &crate::App) -> Vec<Label> {
    let sources = super::gameplay::Sources::read(&app.session);
    let index = sources.index(app.session.markers(), &app.layers, &Default::default());
    label_sources(&app.desk(), &index)
}

/// Refresh only camera-dependent state. The map annotations keep their
/// existing distance cap and gameplay captions take their marker's tier.
pub(crate) fn update_labels(
    labels: &mut [Label],
    eye: Vec3,
    wall: &[geometry::Tri],
    projected: &Projected,
) {
    for label in &mut *labels {
        label.alpha = label.target.map_or(1.0, |t| projected.near_alpha(t));
        label.hovered = label.target.is_some_and(|t| projected.hovered(t));
    }
    mark_occluded(labels, eye, wall);
}

/// The captions over the game's picture (docs/apps/studio/game-view.md,
/// "Studio's marks over the picture"): only the selection's, a map
/// annotation's and the one under the pointer show, unless every label is
/// asked for (`all_labels`). A quiet marker (one `drawn` says no to) has
/// none, whatever is near the pointer, until it is `hover`ed itself. One the
/// level's depth (`depth`, the picture's camera) stands in front of is hidden,
/// unless X-ray is on (no `depth`).
pub(crate) fn update_picture_labels(
    labels: &mut [Label],
    projected: &Projected,
    depth: Option<&super::picture_depth::Depth>,
    all_labels: bool,
    drawn: impl Fn(Target) -> bool,
    hover: Option<Target>,
) {
    for label in &mut *labels {
        let quiet = label.target.is_some_and(|t| !drawn(t));
        let under = label.target.is_some() && label.target == hover;
        // Only the few shown draw, so none fades with distance; a mark the
        // projection culled (off the picture, past the far tier) has none.
        label.alpha = label.target.map_or(1.0, |t| if projected.glyph_visible(t) || label.selected { 1.0 } else { 0.0 });
        label.hovered = under;
        label.pointer_hover = !quiet;
        label.base = label.target.is_none() || !quiet && (label.selected || all_labels);
        let [x, y, z] = label.position;
        label.occluded = !label.selected && depth.is_some_and(|d| !d.visible([x, y, z + 0.5]));
    }
}

/// Rays at most this many labels per projection. Selection and hover take
/// precedence, then nearer visible candidates and their stable target IDs.
const OCCLUSION_RAYS: usize = 128;

fn mark_occluded(labels: &mut [Label], eye: Vec3, wall: &[geometry::Tri]) {
    let mut candidates = Vec::new();
    for (i, label) in labels.iter_mut().enumerate() {
        let delta = sub(label.position, eye);
        let distance = dot(delta, delta);
        label.occluded = true;
        if label.alpha > 0.0
            && (label.base || label.hovered || label.target.is_none())
            && (label.target.is_some() || distance <= theme::LABEL_DISTANCE.powi(2))
        {
            candidates.push((i, !label.selected, !label.hovered, distance, label.target));
        }
    }
    candidates.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then(a.2.cmp(&b.2))
            .then(a.3.total_cmp(&b.3))
            .then(a.4.cmp(&b.4))
    });
    for (i, ..) in candidates.into_iter().take(OCCLUSION_RAYS) {
        labels[i].occluded = blocked(wall, eye, labels[i].position);
    }
}

/// Whether level geometry lies between the eye and a point (lifted half a
/// unit, so a marker on the floor does not hide in it).
fn blocked(wall: &[geometry::Tri], eye: Vec3, point: Vec3) -> bool {
    let to = add(point, [0.0, 0.0, 0.5]);
    let delta = sub(to, eye);
    let length = dot(delta, delta).sqrt();
    let reach = length - 0.5;
    if reach <= 0.0 {
        return false;
    }
    let ray = geometry::Ray { origin: eye, dir: scale(delta, 1.0 / length) };
    let lo = [0, 1, 2].map(|i| eye[i].min(to[i]));
    let hi = [0, 1, 2].map(|i| eye[i].max(to[i]));
    wall.iter().any(|t| {
        (0..3).all(|i| {
            let (a, b, c) = (t.p[0][i], t.p[1][i], t.p[2][i]);
            a.max(b).max(c) >= lo[i] && a.min(b).min(c) <= hi[i]
        }) && ray.triangle(&t.p).is_some_and(|d| d < reach)
    })
}

/// Most captions drawn at once.
const LABEL_CAP: usize = 24;
/// A caption's size on screen, for the collision pass.
const GLYPH_W: f32 = 7.0;
const LABEL_H: f32 = 16.0;
/// How near the pointer picks a label, in pixels.
const HOVER_RADIUS: f32 = 28.0;

/// A caption that survived the culls, where it is placed and how it ranks.
struct Slot {
    at: [f32; 2],
    size: [f32; 2],
    selected: bool,
    hovered: bool,
    target: Option<Target>,
    distance: f32,
}

/// The screen-space collision pass: nearest first (selected and hovered
/// before any), a caption is kept only if it overlaps no kept one, up to
/// `cap`. Returns the kept slots' indices.
fn declutter(slots: &[Slot], cap: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..slots.len()).collect();
    order.sort_by(|&a, &b| {
        slots[b]
            .selected
            .cmp(&slots[a].selected)
            .then(slots[b].hovered.cmp(&slots[a].hovered))
            .then(slots[a].distance.total_cmp(&slots[b].distance))
            .then(slots[a].target.cmp(&slots[b].target))
    });
    let mut kept: Vec<usize> = Vec::new();
    for i in order {
        if kept.len() == cap {
            break;
        }
        let a = &slots[i];
        let clear = kept.iter().all(|&k| {
            let o = &slots[k];
            a.at[0] >= o.at[0] + o.size[0]
                || o.at[0] >= a.at[0] + a.size[0]
                || a.at[1] >= o.at[1] + o.size[1]
                || o.at[1] >= a.at[1] + a.size[1]
        });
        if clear {
            kept.push(i);
        }
    }
    kept
}

/// A caption to draw: where, what, in what colour.
struct Caption {
    at: [f32; 2],
    text: String,
    color: Color,
    alpha: f32,
    /// A selected placement's caption: the viewport's selection label
    /// takes its place ([`draw_labels`]).
    selected_placement: bool,
}

/// The captions drawn for a view: in range and in frustum, not behind
/// geometry, shown by default or under the pointer, then decluttered. The
/// pointer's label also shows its detail.
fn projected_labels(
    cam: &Camera,
    [w, h]: [f32; 2],
    labels: &[Label],
    pointer: Option<[f32; 2]>,
) -> Vec<Caption> {
    let eye = cam.eye();
    let matrix = cam.view_proj(w / h);
    let [dx, dy] = theme::LABEL_OFFSET;
    // (label, anchor, distance) for those in range and in the frustum.
    let inside: Vec<(&Label, [f32; 2], f32)> = labels
        .iter()
        .filter(|l| l.alpha > 0.0 && !l.occluded)
        .filter_map(|label| {
            let delta = sub(label.position, eye);
            let distance = dot(delta, delta);
            if label.target.is_none() && distance > theme::LABEL_DISTANCE.powi(2) {
                return None;
            }
            let [x, y, z] = label.position;
            let [cx, cy, cz, cw] = transform(&matrix, [x, y, z, 1.0]);
            if !(cw > 0.0 && (0.0..=cw).contains(&cz) && cx.abs() <= cw && cy.abs() <= cw) {
                return None;
            }
            let anchor = [(1.0 + cx / cw) * w * 0.5, (1.0 - cy / cw) * h * 0.5];
            Some((label, anchor, distance))
        })
        .collect();
    let hovered = inside.iter().position(|(label, ..)| label.hovered).or_else(|| pointer.and_then(|p| {
        inside
            .iter()
            .enumerate()
            .filter(|(_, (label, ..))| label.target.is_none() || label.pointer_hover)
            .map(|(i, (_, a, _))| (i, (a[0] - p[0]).hypot(a[1] - p[1])))
            .filter(|(_, d)| *d <= HOVER_RADIUS)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }));
    let shown: Vec<(usize, String)> = inside
        .iter()
        .enumerate()
        .filter(|(i, (l, ..))| l.base || hovered == Some(*i))
        .map(|(i, (l, ..))| {
            let text = l.caption(hovered == Some(i) || l.show_detail);
            (i, text)
        })
        .collect();
    let slots: Vec<Slot> = shown
        .iter()
        .map(|(i, text)| {
            let (label, anchor, distance) = inside[*i];
            Slot {
                at: [anchor[0] + dx, anchor[1] + dy],
                size: [text.chars().count() as f32 * GLYPH_W + 4.0, LABEL_H],
                selected: label.selected,
                hovered: hovered == Some(*i),
                target: label.target,
                distance,
            }
        })
        .collect();
    declutter(&slots, LABEL_CAP)
        .into_iter()
        .map(|k| Caption {
            at: slots[k].at,
            text: shown[k].1.clone(),
            color: inside[shown[k].0].0.color,
            alpha: inside[shown[k].0].0.alpha,
            selected_placement: slots[k].selected && matches!(slots[k].target, Some(Target::Placement(..))),
        })
        .collect()
}

/// Draw the captions over the viewport. With `labelled_selection` a
/// selected placement's caption is left out: the selection's label
/// (`gizmo_look::label_spot`) names it, clear of the gizmo. Returns the
/// screen rectangles (x0, y0, x1, y1) of the captions drawn.
pub(crate) fn draw_labels(
    ui: &dear_imgui_rs::Ui,
    cam: &Camera,
    rect: [f32; 4],
    labels: &[Label],
    labelled_selection: bool,
    avoid: &[[f32; 4]],
) -> Vec<[f32; 4]> {
    let m = ui.io().mouse_pos();
    let pointer = [m[0] - rect[0], m[1] - rect[1]];
    let inside = (0.0..=rect[2]).contains(&pointer[0]) && (0.0..=rect[3]).contains(&pointer[1]);
    let mut captions = projected_labels(cam, [rect[2], rect[3]], labels, inside.then_some(pointer));
    captions.retain(|c| {
        if labelled_selection && c.selected_placement {
            return false;
        }
        let [w, h] = ui.calc_text_size(&c.text);
        let [x, y] = [rect[0] + c.at[0], rect[1] + c.at[1]];
        !avoid.iter().any(|&[l, t, r, b]| l < x + w + 1.0 && x < r && t < y + h + 1.0 && y < b)
    });
    draw_marks(
        ui,
        rect,
        captions.iter().map(|c| Mark::Text(c.at, &c.text, c.color, c.alpha)),
    );
    captions
        .iter()
        .map(|c| {
            let [w, h] = ui.calc_text_size(&c.text);
            let (x, y) = (rect[0] + c.at[0], rect[1] + c.at[1]);
            [x, y, x + w + 1.0, y + h + 1.0]
        })
        .collect()
}

/// The caption a placement's label gives it while selected: its text and
/// detail, as the viewport's caption showed it. `None` when no label
/// names it.
pub(crate) fn selected_caption(labels: &[Label], block: scenario_edit::BlockKind, index: usize) -> Option<String> {
    let label = labels.iter().find(|l| l.target == Some(Target::Placement(block, index)))?;
    Some(label.caption(true))
}

pub(crate) fn snapshot_labels(rgba: &mut [u8], size: [u32; 2], cam: &Camera, labels: &[Label]) {
    let captions = projected_labels(cam, size.map(|n| n as f32), labels, None);
    paint_marks(
        rgba,
        size,
        captions.iter().map(|c| Mark::Text(c.at, &c.text, c.color, c.alpha)),
    );
}

impl Scene {
    /// Leave out the marks of what is not selected: the links, the
    /// players' lines and names, the views and the loose objects' crosses.
    /// A played recording's path stays: playing it asked for it.
    fn quiet(&mut self) {
        self.links.clear();
        self.players.clear();
        self.frustums.clear();
        self.glyphs.retain(|&(.., selected)| selected);
    }

    /// What `live` shows, empty with the Live layer off.
    pub(crate) fn of(desk: &Desk<'_>, live: &LiveScene<'_>) -> Self {
        if !desk.layers.visible(LayerId::Live) {
            return Self::default();
        }
        let sample = live.sample;
        let mut bounds = live.bounds.borrow_mut();
        bounds.prepare(desk.session, sample);
        let mut scene = Self::new(sample, desk.session, &bounds, live.selected, live.linked_kinds);
        if live.frustums {
            // A game view of no player (player byte 255) is the eye the
            // editor's picture is seen from, not a player's: drawn in the
            // game its far face filled the screen and moved with every
            // camera move. Players' views keep their frustums.
            scene.frustums = sample
                .cameras
                .iter()
                .filter(|v| v.is_game() && (v.key >> 8) & 0xff != u32::from(u8::MAX))
                .filter_map(|v| frustum(v, FRUSTUM_DEPTH))
                .collect();
        }
        scene.path = live.path.to_vec();
        scene
    }

    fn new(
        sample: &Sample,
        session: &Session,
        bounds: &ModelBounds,
        selected_object: Option<u32>,
        linked_kinds: u32,
    ) -> Self {
        let poses = WorldPoses::new(sample);
        let markers: HashMap<_, _> = session
            .markers()
            .iter()
            .filter_map(|m| {
                let kind = scenario_edit::layout::block(m.block).object_type?;
                (linked_kinds & (1 << kind) != 0).then_some(((kind, m.index), m))
            })
            .collect();
        let players: HashMap<_, _> = sample
            .players
            .iter()
            .filter_map(|p| Some((p.unit?, p)))
            .collect();
        let mut scene = Self::default();
        let selected = session.selection();
        for object in &sample.objects {
            let Some(pose) = poses.0.get(&object.id).copied().flatten() else {
                continue;
            };
            let placed = object
                .placement
                .and_then(|i| markers.get(&(i16::from(object.kind), usize::from(i))));
            let selected_here = Some(object.id) == selected_object
                || placed.is_some_and(|m| selected.contains(&(m.block, m.index)));
            if bounds.bounds(object.tag).is_none() {
                scene.glyphs.push((
                    pose.position,
                    geometry::MARKER_RADIUS * pose.scale.abs(),
                    selected_here,
                ));
            }
            if let Some(tag) = object.tag {
                let mut instance =
                    Instance::at(pose.position, pose.axes, pose.scale, selected_here);
                if let Some(light) = session.scene().and_then(|s| s.light_at(pose.position)) {
                    instance.tint[..3].copy_from_slice(&object_light(light));
                }
                scene.instances.push((TagId(tag), instance));
                scene.outline_shapes.push(ObjectShape {
                    id: object.id,
                    parent: object.parent,
                    tag: TagId(tag),
                    row: placed.map(|m| (m.block, m.index)),
                    selected: selected_here,
                    transform: instance,
                    mesh: bounds.bare.get(&TagId(tag)).cloned(),
                });
            }
            if let Some(m) = placed {
                scene.linked.insert((m.block, m.index));
                let delta = sub(m.position, pose.position);
                if dot(delta, delta) > 1.0e-8 {
                    scene.links.push((m.position, pose.position));
                }
            }
            if let Some(player) = players.get(&object.id) {
                let label = if player.team < 0 {
                    player.name.clone()
                } else {
                    format!("{} · Team {}", player.name, player.team)
                };
                scene.players.push(Player {
                    pos: pose.position,
                    aim: player.aim,
                    label,
                    color: theme::team_color(i64::from(player.team)),
                    body: object.body,
                    shield: object.shield,
                });
            }
        }
        scene
    }

    /// Pixel coordinates relative to the viewport, at this camera and size.
    fn annotations<'a>(
        &'a self,
        camera: &'a Camera,
        size: [f32; 2],
        by_game: bool,
    ) -> impl Iterator<Item = Mark<'a>> {
        let project = move |p| {
            camera
                .project(p, size[0] / size[1])
                .map(|q| [q[0] * size[0], q[1] * size[1]])
                .filter(|q| q.iter().all(|v| v.is_finite()))
        };
        let glyphs = self
            .glyphs
            .iter()
            .flat_map(move |&(center, radius, selected)| {
                let color = if selected { theme::ACCENT } else { theme::DIM };
                let color = [color[0], color[1], color[2]].map(|c| (c * 255.0).round() as u8);
                (0..3).filter_map(move |axis| {
                    let mut extent = [0.0; 3];
                    extent[axis] = radius;
                    let a = project(sub(center, extent))?;
                    let b = project(add(center, extent))?;
                    Some(Mark::Line(a, b, color, 1.0))
                })
            });
        let links = self.links.iter().filter_map(move |&(a, b)| {
            Some(Mark::Line(project(a)?, project(b)?, [190, 176, 140], 1.0))
        });
        let players = self.players.iter().filter_map(move |p| {
            let pos = project(p.pos)?;
            let aim = project(add(p.pos, scale(p.aim, 2.5)))
                .map(|end| Mark::Line(pos, end, p.color, 2.0));
            let origin = [pos[0] + 7.0, pos[1] - 25.0];
            let label = Some(Mark::Text(origin, &p.label, p.color, 1.0));
            let bar = |offset: f32, value: f32, color| {
                let a = [origin[0], origin[1] + offset];
                let track = Mark::Line(a, [a[0] + 38.0, a[1]], [40, 44, 48], 3.0);
                let fill = (value > 0.0).then(|| {
                    Mark::Line(a, [a[0] + 38.0 * value.min(1.0), a[1]], color, 3.0)
                });
                [Some(track), fill]
            };
            let [st, sf] = bar(18.0, p.shield, [96, 194, 255]);
            let [bt, bf] = bar(22.0, p.body, [112, 220, 134]);
            Some([aim, label, st, sf, bt, bf].into_iter().flatten())
        }).flatten();
        let frustums = self.frustums.iter().flat_map(move |pyramid| {
            let [apex, a, b, c, d] = *pyramid;
            [
                (apex, a),
                (apex, b),
                (apex, c),
                (apex, d),
                (a, b),
                (b, c),
                (c, d),
                (d, a),
            ]
            .into_iter()
            .filter_map(move |(p, q)| {
                Some(Mark::Line(project(p)?, project(q)?, [255, 200, 64], 1.0))
            })
        });
        let path = self
            .path
            .windows(2)
            .filter_map(move |w| Some(Mark::Line(project(w[0])?, project(w[1])?, PATH_COLOR, 2.0)));
        // The crosses, links, frustums and path are the game's
        // once it draws them (`Self::world`); the players' aim lines,
        // names and bars stay: they change with every sample, and the
        // game's marks are sent again when they change.
        glyphs
            .chain(links)
            .chain(frustums)
            .chain(path)
            .filter(move |_| !by_game)
            .chain(players)
    }

    /// The scene's crosses, links, view frustums and recording path in
    /// world space, for the game to draw
    /// (`super::world_marks`), in the looks `annotations` gives them.
    pub(crate) fn world(&self, marks: &mut super::world_marks::Marks) {
        let rgba = |[r, g, b]: Color| [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, 1.0];
        for &(center, radius, selected) in &self.glyphs {
            marks.cross(center, radius, if selected { theme::ACCENT } else { theme::DIM }, if selected { SELECTED_WIDTH } else { MARK_WIDTH });
        }
        for &(a, b) in &self.links {
            marks.line(a, b, rgba([190, 176, 140]), MARK_WIDTH);
        }
        for pyramid in &self.frustums {
            marks.pyramid(*pyramid, rgba([255, 200, 64]), MARK_WIDTH);
        }
        for w in self.path.windows(2) {
            marks.line(w[0], w[1], rgba(PATH_COLOR), MARK_WIDTH);
        }
    }

    pub(super) fn overlay(&self, ui: &dear_imgui_rs::Ui, cam: &Camera, rect: [f32; 4], by_game: bool) {
        draw_marks(ui, rect, self.annotations(cam, [rect[2], rect[3]], by_game));
    }

    pub(crate) fn snapshot(&self, rgba: &mut [u8], size: [u32; 2], cam: &Camera) {
        paint_marks(rgba, size, self.annotations(cam, size.map(|n| n as f32), false));
    }
}

fn draw_marks<'a>(
    ui: &dear_imgui_rs::Ui,
    rect: [f32; 4],
    marks: impl IntoIterator<Item = Mark<'a>>,
) {
    let [x, y, w, h] = rect;
    let offset = |p: [f32; 2]| [x + p[0], y + p[1]];
    let rgba = |[r, g, b]: Color| {
        [
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
            1.0,
        ]
    };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
    for mark in marks {
        match mark {
            Mark::Line(a, b, c, thickness) => {
                list.add_line(offset(a), offset(b), rgba(c))
                    .thickness(thickness)
                    .build();
            }
            Mark::Text(a, text, c, alpha) => {
                list.add_text(offset([a[0] + 1.0, a[1] + 1.0]), [0.0, 0.0, 0.0, alpha], text);
                let mut ink = rgba(c);
                ink[3] = alpha;
                list.add_text(offset(a), ink, text);
            }
        }
    }
}

fn paint_marks<'a>(rgba: &mut [u8], size: [u32; 2], marks: impl IntoIterator<Item = Mark<'a>>) {
    let mut canvas = Pixels { rgba, size };
    for mark in marks {
        match mark {
            Mark::Line(a, b, c, thickness) => canvas.line(a, b, thickness, c),
            Mark::Text(a, text, c, alpha) => {
                canvas.text([a[0] + 1.0, a[1] + 1.0], text, [0; 3], alpha);
                canvas.text(a, text, c, alpha);
            }
        }
    }
}

enum Mark<'a> {
    Line([f32; 2], [f32; 2], Color, f32),
    Text([f32; 2], &'a str, Color, f32),
}

// The API's snapshot has no ImGui context. Composite its screen-space
// annotations onto the renderer's readback with the window's own font.
struct Pixels<'a> {
    rgba: &'a mut [u8],
    size: [u32; 2],
}

impl Pixels<'_> {
    fn pixel(&mut self, x: i32, y: i32, color: Color, alpha: f32) {
        if x < 0 || y < 0 || x as u32 >= self.size[0] || y as u32 >= self.size[1] {
            return;
        }
        let i = 4 * (y as usize * self.size[0] as usize + x as usize);
        for (dst, src) in self.rgba[i..i + 3].iter_mut().zip(color) {
            *dst = (f32::from(*dst) * (1.0 - alpha) + f32::from(src) * alpha).round() as u8;
        }
    }

    fn line(&mut self, a: [f32; 2], b: [f32; 2], thickness: f32, color: Color) {
        // Clip the segment before walking pixels: a point just in front of
        // the camera can project well outside the image.
        let d = [b[0] - a[0], b[1] - a[1]];
        let mut t0 = 0.0f32;
        let mut t1 = 1.0f32;
        for (axis, extent) in self.size.into_iter().enumerate() {
            let hi = extent as f32;
            if d[axis] == 0.0 {
                if !(0.0..hi).contains(&a[axis]) {
                    return;
                }
            } else {
                let lo_t = -a[axis] / d[axis];
                let hi_t = (hi - a[axis]) / d[axis];
                t0 = t0.max(lo_t.min(hi_t));
                t1 = t1.min(lo_t.max(hi_t));
            }
        }
        if t0 > t1 {
            return;
        }
        let steps = ((t1 - t0) * d[0].abs().max(d[1].abs()))
            .ceil()
            .min(self.size[0].max(self.size[1]) as f32)
            .max(1.0) as u32;
        let r = (thickness / 2.0) as i32;
        for i in 0..=steps {
            let t = t0 + (t1 - t0) * i as f32 / steps as f32;
            let x = (a[0] + t * d[0]).round() as i32;
            let y = (a[1] + t * d[1]).round() as i32;
            for yy in y.saturating_sub(r)..=y.saturating_add(r) {
                for xx in x.saturating_sub(r)..=x.saturating_add(r) {
                    self.pixel(xx, yy, color, 1.0);
                }
            }
        }
    }

    fn text(&mut self, at: [f32; 2], text: &str, color: Color, alpha: f32) {
        use ab_glyph::{Font, FontRef, ScaleFont, point};
        let font =
            FontRef::try_from_slice(crate::theme::INTER_REGULAR).expect("bundled Inter font");
        let scaled = font.as_scaled(crate::theme::FONT_SIZE);
        let mut x = at[0];
        let mut previous = None;
        for ch in text.chars() {
            let id = font.glyph_id(ch);
            if let Some(prev) = previous {
                x += scaled.kern(prev, id);
            }
            let glyph =
                id.with_scale_and_position(scaled.scale(), point(x, at[1] + scaled.ascent()));
            if let Some(outline) = font.outline_glyph(glyph) {
                let bounds = outline.px_bounds();
                if bounds.max.x >= 0.0
                    && bounds.max.y >= 0.0
                    && bounds.min.x < self.size[0] as f32
                    && bounds.min.y < self.size[1] as f32
                {
                    outline.draw(|dx, dy, coverage| {
                        self.pixel(
                            bounds.min.x as i32 + dx as i32,
                            bounds.min.y as i32 + dy as i32,
                            color,
                            coverage * alpha,
                        );
                    });
                }
            }
            x += scaled.h_advance(id);
            previous = Some(id);
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::App;
    use agent_proto::live::Player as LivePlayer;
    use scenario_edit::Reference;
    use scenario_edit::geometry::Marker;

    /// The game draws the scene's crosses, view frustums and recording
    /// path from world marks, in the looks the 2D annotations give them.
    #[test]
    fn the_scene_marks_for_the_game_are_crosses_pyramids_and_a_path() {
        let far = |y: f32, z: f32| [1.0, y, z];
        let scene = Scene {
            glyphs: vec![([0.0; 3], 0.25, false)],
            frustums: vec![[[0.0; 3], far(1.0, 1.0), far(-1.0, 1.0), far(-1.0, -1.0), far(1.0, -1.0)]],
            path: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]],
            ..Scene::default()
        };
        let mut marks = super::super::world_marks::Marks::default();
        scene.world(&mut marks);
        let geometry = marks.geometry();
        let segments: usize = geometry.wires.iter().map(|g| g.segments.len()).sum();
        assert_eq!(segments, 3 + 8 + 2, "a cross, a pyramid, two path pieces");
        assert_eq!(geometry.fills.len(), 6, "the pyramid's faint far face");
        assert!(geometry.wires.iter().any(|g| g.width == 2.0 && g.color[1] > 0.8), "the path is green and 2 wide");
        assert!(geometry.check().is_ok());
    }

    #[test]
    fn oversized_streamed_mesh_uses_the_pick_sphere_and_glyph_fallback() {
        let limit = scenario_edit::scene::MAX_MODEL_TRIANGLES;
        assert!(accepts_live_triangle(limit - 1));
        assert!(!accepts_live_triangle(limit));
    }

    #[test]
    fn scene_cache_reuses_nan_payloads_and_invalidates_changed_bits() {
        use crate::app::Action;
        use crate::play::testing::Temp;
        let temp = Temp::new("scene-cache-nan");
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.dispatch(Action::OpenSource(temp.map("example")));
        app.layers.set(LayerId::Live, true);
        app.pairing.stream_map = serde_json::json!({
            "epoch": 1, "name": "example", "checksum": app.session.source_checksum()
        });
        app.pairing.shown = Some(Sample {
            epoch: 1,
            tick: 1,
            stale: false,
            cameras: Vec::new(),
            objects: vec![Object {
                id: 1,
                body: f32::from_bits(0x7fc0_1234),
                ..Default::default()
            }],
            players: vec![LivePlayer {
                unit: Some(1),
                aim: [f32::from_bits(0x7fc0_4321); 3],
                ..Default::default()
            }],
        });
        let mut cache = SceneCache::default();
        let (original, changed) = cache.shown(&app.desk(), Some(&app));
        assert!(changed);
        let (again, changed) = cache.shown(&app.desk(), Some(&app));
        assert!(!changed);
        assert!(std::sync::Arc::ptr_eq(&original, &again));
        app.pairing.shown.as_mut().unwrap().players[0].aim[0] = f32::from_bits(0x7fc0_4322);
        assert!(cache.shown(&app.desk(), Some(&app)).1);
    }

    /// With no Live marks asked for, the streamed objects are linked and
    /// picked but nothing of theirs is drawn; asking draws them again.
    #[test]
    fn live_objects_are_quiet_until_show_asks_for_them() {
        let mut scene = Scene {
            links: vec![([0.0; 3], [1.0; 3])],
            glyphs: vec![([0.0; 3], 1.0, false), ([2.0; 3], 1.0, true)],
            frustums: vec![[[0.0; 3]; 5]],
            path: vec![[0.0; 3], [1.0; 3]],
            linked: BTreeSet::from([(BlockKind::Vehicles, 0)]),
            ..Default::default()
        };
        scene.quiet();
        assert!(scene.links.is_empty() && scene.frustums.is_empty() && scene.players.is_empty());
        assert_eq!(scene.glyphs, [([2.0; 3], 1.0, true)], "the selected object keeps its cross");
        assert_eq!((scene.path.len(), scene.linked.len()), (2, 1));
    }

    #[test]
    fn a_game_view_frustum_is_a_pyramid_along_its_camera() {
        let view = View {
            position: [1.0, 2.0, 3.0],
            forward: [0.0, 3.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: std::f32::consts::FRAC_PI_2,
            near: 0.1,
            far: 1.5,
            viewport: [0, 0, 480, 640],
            ..View::default()
        };
        let [apex, tl, tr, br, bl] = frustum(&view, FRUSTUM_DEPTH).unwrap();
        assert_eq!(apex, view.position);
        // Clamped to the far plane; tan(45°) = 1, so the half height is the
        // depth and the half width is that by the 4:3 viewport.
        let close = |a: Vec3, b: Vec3| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
        assert!(close(tl, [1.0 - 2.0, 3.5, 4.5]), "{tl:?}");
        assert!(close(tr, [1.0 + 2.0, 3.5, 4.5]), "{tr:?}");
        assert!(close(br, [3.0, 3.5, 1.5]), "{br:?}");
        assert!(close(bl, [-1.0, 3.5, 1.5]), "{bl:?}");
        assert!(
            frustum(
                &View {
                    fov: 0.0,
                    ..view.clone()
                },
                2.0
            )
            .is_none()
        );
        assert!(
            frustum(
                &View {
                    up: [0.0, 1.0, 0.0],
                    ..view.clone()
                },
                2.0
            )
            .is_none()
        );
        assert!(
            frustum(
                &View {
                    position: [f32::NAN; 3],
                    ..view
                },
                2.0
            )
            .is_none()
        );
    }

    fn label(x: f32, y: f32, text: &str) -> Label {
        Label::new([x, y, 0.0], text.to_owned(), [255; 3])
    }

    fn cam() -> Camera {
        Camera {
            target: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            distance: 10.0,
            ..Default::default()
        }
    }

    #[test]
    fn gameplay_labels_are_culled_by_distance_and_viewport() {
        let labels = [
            label(0.0, 0.0, "in view"),
            label(-theme::LABEL_DISTANCE - 1.0, 0.0, "far"),
            label(11.0, 0.0, "behind camera"),
            label(0.0, 30.0, "offscreen"),
        ];
        let shown = projected_labels(&cam(), [256.0; 2], &labels, None);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].text, "in view");
    }

    #[test]
    fn hidden_by_default_until_hovered_and_occluded_never() {
        let mut quiet = label(0.0, 0.0, "Respawn");
        quiet.base = false;
        quiet.target = Some(Target::Placement(BlockKind::NetgameEquipment, 0));
        quiet.pointer_hover = true;
        quiet.detail = "30 s".to_owned();
        let labels = [quiet];
        assert!(projected_labels(&cam(), [256.0; 2], &labels, None).is_empty());
        let at = {
            let c = cam();
            let m = c.view_proj(1.0);
            let [cx, cy, _, cw] = transform(&m, [0.0, 0.0, 0.0, 1.0]);
            [(1.0 + cx / cw) * 128.0, (1.0 - cy / cw) * 128.0]
        };
        let shown = projected_labels(&cam(), [256.0; 2], &labels, Some(at));
        assert_eq!(shown[0].text, "Respawn 30 s");
        let mut labels = labels;
        labels[0].occluded = true;
        assert!(projected_labels(&cam(), [256.0; 2], &labels, Some(at)).is_empty());
    }

    #[test]
    fn a_hill_is_one_caption_at_its_points_centroid() {
        use scenario_edit::{gameplay_view, marker_view};
        let corners: Vec<_> = [[0.0; 3], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0]]
            .into_iter()
            .enumerate()
            .map(|(index, position)| geometry::Marker {
                block: BlockKind::NetgameFlags,
                index,
                position,
                axes: geometry::rotation([0.0; 3]),
                scale: 1.0,
                object: None,
            })
            .collect();
        let mut app = App::new();
        app.session.open_reference(scenario_edit::Reference {
            markers: corners.clone(),
            ..Default::default()
        });
        app.session.select(Some((BlockKind::NetgameFlags, 2)));
        let placed = marker_view::placed_with(
            &corners,
            |_| Gameplay {
                flag_type: Some(11),
                identifier: Some(1),
                ..Default::default()
            },
            |_| marker_view::game_markers::Item::Equipment,
            |_| false,
            None,
            |_| None,
        );
        let index = gameplay_view::index(placed, &[], &app.layers);
        let labels = label_sources(&app.desk(), &index);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[0].position, [1.0, 1.0, 0.0]);
        assert!(labels[0].selected);
    }

    #[test]
    fn captions_fade_with_their_marker_and_hover_reveals_far_detail() {
        let marker = geometry::Marker {
            block: BlockKind::Machines,
            index: 0,
            position: [0.0; 3],
            axes: geometry::rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        };
        let row = Annotation::fallback(marker, None);
        let mut caption = label(0.0, 0.0, "Machine");
        caption.target = Some(row.target);
        caption.detail = "group 2".into();
        let mut labels = [caption];
        let rows = [row];
        let mut projected = Projected::default();
        for (distance, hovered, expected) in [
            (18.0, false, 1.0),
            (21.0, false, 0.5),
            (24.0, false, 0.0),
            (60.0, true, 1.0),
        ] {
            let camera = Camera { distance, ..cam() };
            projected.repack(
                &rows,
                &Default::default(),
                &camera,
                [256; 2],
                &[],
                None,
                hovered.then_some(rows[0].target),
            );
            update_labels(&mut labels, camera.eye(), &[], &projected);
            let shown = projected_labels(&camera, [256.0; 2], &labels, None);
            if expected == 0.0 {
                assert!(shown.is_empty());
            } else {
                assert_eq!(shown.len(), 1);
                assert!((shown[0].alpha - expected).abs() < 1e-5);
                assert_eq!(shown[0].text.contains("group 2"), hovered);
            }
        }
    }

    #[test]
    fn collisions_keep_the_nearest_or_selected_and_a_cap_holds() {
        let slot = |x: f32, distance: f32, selected: bool| Slot {
            at: [x, 10.0],
            size: [50.0, 16.0],
            selected,
            hovered: false,
            target: None,
            distance,
        };
        // Overlapping: the nearer wins; apart: both stay.
        assert_eq!(declutter(&[slot(0.0, 9.0, false), slot(20.0, 3.0, false)], 9), [1]);
        assert_eq!(declutter(&[slot(0.0, 9.0, false), slot(60.0, 3.0, false)], 9), [1, 0]);
        // A selected one beats a nearer one.
        assert_eq!(declutter(&[slot(0.0, 9.0, true), slot(20.0, 3.0, false)], 9), [0]);
        // The cap keeps the nearest.
        let many: Vec<_> = (0..10).map(|i| slot(i as f32 * 60.0, i as f32, false)).collect();
        assert_eq!(declutter(&many, 3), [0, 1, 2]);
    }

    #[test]
    fn a_wall_between_the_eye_and_a_marker_hides_it() {
        let wall = [geometry::Tri {
            p: [[-5.0, 5.0, -5.0], [5.0, 5.0, -5.0], [0.0, 5.0, 5.0]],
            n: [0.0, 1.0, 0.0],
        }];
        assert!(blocked(&wall, [0.0; 3], [0.0, 10.0, 0.0]));
        assert!(!blocked(&wall, [0.0; 3], [0.0, 3.0, 0.0]));
        assert!(!blocked(&wall, [0.0, 10.0, 0.0], [0.0, 12.0, 0.0]));
        let mut labels = [label(0.0, 10.0, "behind"), label(0.0, 3.0, "front")];
        mark_occluded(&mut labels, [0.0; 3], &wall);
        assert_eq!((labels[0].occluded, labels[1].occluded), (true, false));
    }

    #[test]
    fn attached_weapon_uses_the_streamed_parent_and_placement_indices_are_per_block() {
        let vehicle = Object {
            id: 0x10032,
            tag: Some(44),
            kind: 1,
            position: [3.0, 4.0, 5.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            scale: 2.0,
            placement: Some(0),
            ..Object::default()
        };
        let weapon = Object {
            id: 0x20010,
            tag: Some(51),
            kind: 2,
            parent: Some(vehicle.id),
            position: [1.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: vehicle.up,
            scale: 1.0,
            ..Object::default()
        };
        let orphan = Object {
            id: 0x10011,
            parent: Some(0x20032),
            ..weapon
        };
        let sample = Sample {
            epoch: 1,
            tick: 1,
            stale: false,
            cameras: Vec::new(),
            objects: vec![weapon, orphan, vehicle],
            players: vec![LivePlayer {
                unit: Some(vehicle.id),
                name: "Rook".to_owned(),
                team: 1,
                aim: [1.0, 0.0, 0.0],
                ..Default::default()
            }],
        };
        let markers = [BlockKind::Scenery, BlockKind::Vehicles].map(|block| Marker {
            block,
            index: 0,
            position: [0.0; 3],
            axes: scenario_edit::geometry::rotation([0.0; 3]),
            object: None,
            scale: 1.0,
        });
        let mut session = Session::new();
        session.open_reference(Reference {
            name: "fixture".into(),
            world: Vec::new(),
            markers: markers.to_vec(),
            scene: None,
        });

        let scene = Scene::new(&sample, &session, &ModelBounds::default(), None, u32::MAX);
        assert_eq!(scene.instances.len(), 2);
        assert_eq!(scene.instances[0].0, TagId(51));
        assert_eq!(scene.instances[0].1.t, [3.0, 6.0, 5.0, 1.0]);
        assert_eq!(scene.instances[0].1.x, [0.0, 2.0, 0.0, 0.0]);
        assert_eq!(scene.linked, BTreeSet::from([(BlockKind::Vehicles, 0)]));
        assert_eq!(scene.links, vec![([0.0; 3], vehicle.position)]);
        assert_eq!(scene.players[0].label, "Rook · Team 1");
        assert_eq!(scene.players[0].aim, [1.0, 0.0, 0.0]);
    }
}
