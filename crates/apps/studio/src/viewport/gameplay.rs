//! Map-dependent annotation inputs, shared by the window and snapshots.
use std::collections::{BTreeMap, BTreeSet};

use scenario_edit::gameplay_view::{self, Annotation, Shape, Target};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::{self, Placed, game_markers::Palette};
use scenario_edit::{BlockKind, Session, geometry};

use super::desk::Desk;
#[cfg(feature = "native")]
use crate::app::tag_doc::{TagDoc, TagEntry};

type Row = (BlockKind, usize);

/// Read authored fields and build grouped hills once. Layer changes and camera
/// motion use these inputs without resolving the map's tags again.
#[derive(Default)]
pub(super) struct Sources {
    placed: Vec<Placed>,
    bounds: Vec<(geometry::Marker, geometry::Bounds)>,
    teams: BTreeMap<Row, u8>,
}

impl Sources {
    pub(super) fn read(session: &Session) -> Self {
        let markers = session.markers();
        let mut teams = BTreeMap::new();
        let mut placed = marker_view::placed_with(
            markers,
            |m| {
                let fields = geometry::Gameplay::of(session.scenario(), m);
                if let Some(team) = fields.team.filter(|t| (0..8).contains(t)) {
                    teams.insert((m.block, m.index), team as u8);
                }
                fields
            },
            |m| session.scenario()
                .and_then(|s| s.object_tag(m.block, m.index))
                .map_or(marker_view::game_markers::Item::Equipment, |r| marker_view::item_of_group(r.group.0)),
            |m| session.has_placement_model(m),
            session.volumes(),
            |m| session.marker_area(m),
        );
        if let Some(scenario) = session.scenario() {
            placed.extend(marker_view::placed_zones(&scenario.spawn_zones().zones));
        }
        let bounds = markers.iter().filter_map(|m| Some((*m, session.placement_bounds(m)?))).collect();
        Self { placed, bounds, teams }
    }

    pub(super) fn index(&self, markers: &[geometry::Marker], layers: &Layers, linked: &BTreeSet<Row>) -> Vec<Annotation> {
        let placed = self.placed.iter()
            .filter(|p| p.members.first().is_none_or(|(block, _)| layers.placement(*block)))
            .cloned()
            .collect();
        let bounds: Vec<_> = self.bounds.iter().copied()
            .filter(|(m, _)| !linked.contains(&(m.block, m.index)))
            .collect();
        let mut index = gameplay_view::index(placed, &bounds, layers);
        if layers.visible(LayerId::Markers) {
            for a in &mut index {
                if let Shape::Bounds { marker, .. } = &a.shape {
                    a.team = self.teams.get(&(marker.block, marker.index)).copied();
                }
            }
            let handled: BTreeSet<_> = index.iter().flat_map(|a| a.members.iter().copied()).collect();
            for m in markers.iter().filter(|m| layers.placement(m.block)) {
                let row = (m.block, m.index);
                if !handled.contains(&row) {
                    index.push(Annotation::fallback(*m, self.teams.get(&row).copied()));
                }
            }
        }
        index
    }
}

/// The annotations the outliner's filter names (`Desk::filter`, matched
/// as the outliner matches a row): each with a member row the filter
/// names. Empty with no filter or no map; a trigger volume has no row.
#[cfg(feature = "native")]
pub(super) fn filtered(desk: &Desk<'_>, index: &[Annotation]) -> BTreeSet<Target> {
    let query = desk.filter.trim();
    let Some(scenario) = desk.session.scenario().filter(|_| !query.is_empty()) else {
        return BTreeSet::new();
    };
    index
        .iter()
        .filter(|a| {
            a.members.iter().any(|&(kind, i)| {
                crate::ui::outliner::placement_matches(query, scenario, kind, i)
            })
        })
        .map(|a| a.target)
        .collect()
}

/// No outliner filters what this build draws.
#[cfg(not(feature = "native"))]
pub(super) fn filtered(_desk: &Desk<'_>, _index: &[Annotation]) -> BTreeSet<Target> {
    BTreeSet::new()
}

/// Keep the current viewing angle and lens when framing a count. In an
/// orthographic view the span controls magnification and the clip slab must
/// include the nearest and furthest members.
pub(super) fn frame_cluster(camera: &geometry::Camera, bounds: &geometry::Bounds, aspect: f32) -> geometry::Camera {
    use geometry::{dot, sub};
    let mut to = geometry::Camera { target: bounds.center(), exact: None, ..*camera };
    let [forward, right, up] = to.basis();
    let tan = (0.5 * to.fov_y).tan();
    let mut span = 1.0_f32;
    let mut distance = 1.0_f32;
    let mut depth = 0.0_f32;
    for corner in 0..8 {
        let p = std::array::from_fn(|i| if corner & (1 << i) == 0 { bounds.min[i] } else { bounds.max[i] });
        let delta = sub(p, to.target);
        let z = dot(delta, forward);
        let half_width = dot(delta, right).abs().max(dot(delta, up).abs() * aspect);
        span = span.max(2.5 * half_width);
        distance = distance.max(half_width / (0.8 * aspect * tan) - z);
        depth = depth.max(z.abs());
    }
    if let Some(ortho) = &mut to.ortho {
        to.distance = depth + 1.0;
        ortho.span = span;
        ortho.near = 0.01;
        ortho.far = to.distance + depth + 1.0;
    } else {
        to.distance = distance.max(depth * 1.02 + 0.1);
    }
    to
}

/// Whether something `t` along `ray` is in front of the level's shown
/// structure: a placement or volume behind a wall is not under the
/// pointer. X-ray (the View menu) picks through.
pub(crate) fn in_front(session: &Session, ray: &geometry::Ray, layers: &Layers, t: f32) -> bool {
    layers.xray || session.wall_distance(ray, layers).is_none_or(|wall| t <= wall + WALL_SLACK)
}

/// How far past a wall's surface a hit still counts as on it, so a
/// placement resting on the floor is not behind the floor it rests on.
const WALL_SLACK: f32 = 0.05;

/// World picking keeps model intersections and restricts glyph hits to the
/// annotation geometry that the current projection actually draws. A hit
/// behind the shown structure is not picked.
pub(super) fn pick(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<Row>,
    projected: Option<&gameplay_view::Projected>,
) -> Option<Row> {
    pick_t(session, ray, layers, linked, projected).map(|(_, row)| row)
}

/// As [`pick`], with how far along the ray the hit is.
pub(super) fn pick_t(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<Row>,
    projected: Option<&gameplay_view::Projected>,
) -> Option<(f32, Row)> {
    let (t, b, i) = session.pick_filtered_linked_t(ray, layers, linked, |b, i| {
        projected.is_none_or(|p| p.glyph_visible(Target::Placement(b, i)))
    })?;
    in_front(session, ray, layers, t).then_some((t, (b, i)))
}

pub(super) fn pick_volume(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    projected: Option<&gameplay_view::Projected>,
) -> Option<usize> {
    pick_volume_t(session, ray, layers, projected).map(|(_, i)| i)
}

pub(super) fn pick_volume_t(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    projected: Option<&gameplay_view::Projected>,
) -> Option<(f32, usize)> {
    let (t, i) = session.pick_filtered_volume_t(ray, layers, |i| {
        projected.is_none_or(|p| p.glyph_visible(Target::Volume(i)))
    })?;
    in_front(session, ray, layers, t).then_some((t, i))
}

/// What the pointer's ray names: the placement the viewport would pick,
/// else the trigger volume.
pub(crate) fn hover_target(
    session: &Session,
    ray: &geometry::Ray,
    layers: &scenario_edit::layers::Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
    projected: Option<&gameplay_view::Projected>,
) -> Option<Target> {
    if let Some((block, index)) = pick(session, ray, layers, linked, projected) {
        return Some(Target::Placement(block, index));
    }
    pick_volume(session, ray, layers, projected).map(Target::Volume)
}

/// The globals' reference to the multiplayer globals (`matg` +0x16c, the
/// datum the game's team colour lookup at 0x0007f720 follows).
const MATG_MULTIPLAYER_GLOBALS_DATUM: u32 = 0x16c;
/// The `mulg` universal block, and in its first element the team colour
/// block (`real_rgb_color`, 12 bytes a team), as
/// `game_core::pad_lightbar::team_palette` reads them in the game.
const MULG_UNIVERSAL: u32 = 0;
const MULG_UNIVERSAL_TEAM_COLOURS: u32 = 0x10;
const RGB_STRIDE: u32 = 12;
/// The `mulg` runtime block, and in its first element the multiplayer
/// constants (`0x002be670`).
const MULG_RUNTIME: u32 = 8;
const MULG_RUNTIME_CONSTANTS: u32 = 0x530;

/// The open map's marker palette (docs/apps/studio/view-gameplay-objects.md,
/// "Colour"): its multiplayer globals' team colours, the colours the game
/// gives Forge's markers, over the shared stand-ins
/// (`game_markers::look::TEAMS`) for a team the map has none for.
/// `Palette::default()` with no map or no team colours.
#[cfg(feature = "native")]
pub(crate) fn map_palette(tags: &TagDoc) -> Palette {
    palette_of(&map_team_colours(tags).unwrap_or_default())
}

/// The tag the datum at `address` in `tag`'s payload names.
#[cfg(feature = "native")]
fn tag_at(tags: &TagDoc, tag: map::TagId, address: u32) -> Option<&TagEntry> {
    let datum = tags.read(tag, address, 4)?;
    tags.tag(map::TagId(u32::from_le_bytes(datum.try_into().ok()?)))
}

/// The multiplayer globals the map's globals name.
#[cfg(feature = "native")]
fn multiplayer_globals(tags: &TagDoc) -> Option<&TagEntry> {
    let matg = tags.tags().iter().find(|t| t.group == map::FourCC(*b"matg"))?;
    tag_at(tags, matg.id, matg.address.checked_add(MATG_MULTIPLAYER_GLOBALS_DATUM)?)
        .filter(|t| t.group == map::FourCC(*b"mulg"))
}

/// The shader the open map gives a hill's boundary and a goal's ring, by its
/// tag path: the multiplayer globals' `hill_shader`, which both of Halo 2's
/// strips read (`game_markers::boundary::SHADER_FIELD`). `None` for a map
/// that names none, such as a campaign level.
#[cfg(feature = "native")]
pub(crate) fn hill_shader(tags: &TagDoc) -> Option<&str> {
    let mulg = multiplayer_globals(tags)?;
    let first = |at: u32| tags.pair(mulg.id, at).filter(|&(count, _)| count > 0).map(|(_, at)| at);
    let runtime = first(mulg.address.checked_add(MULG_RUNTIME)?)?;
    let constants = first(runtime.checked_add(MULG_RUNTIME_CONSTANTS)?)?;
    let datum = constants.checked_add(marker_view::game_markers::boundary::SHADER_FIELD + 4)?;
    let shader = tag_at(tags, mulg.id, datum)?;
    (shader.group == map::FourCC(*b"shad")).then_some(shader.name.as_str())
}

/// The bytes of the map's team colour block, or `None` where a link of
/// the chain (globals, multiplayer globals, its universal element) is
/// missing.
#[cfg(feature = "native")]
fn map_team_colours(tags: &TagDoc) -> Option<Vec<u8>> {
    let mulg = multiplayer_globals(tags)?;
    let (n, universal) = tags.pair(mulg.id, mulg.address.checked_add(MULG_UNIVERSAL)?)?;
    if n == 0 {
        return None;
    }
    let (count, at) = tags.pair(mulg.id, universal.checked_add(MULG_UNIVERSAL_TEAM_COLOURS)?)?;
    let count = count.min(8);
    tags.read(mulg.id, at, count.checked_mul(RGB_STRIDE)?)
}

/// The default palette with each team whose colour `block` holds
/// (12 bytes a team, three little-endian floats) in that colour, clamped to
/// 0 to 1; a non-finite colour keeps its stand-in.
pub(crate) fn palette_of(block: &[u8]) -> Palette {
    let mut palette = Palette::default();
    for (slot, rgb) in palette.teams.iter_mut().zip(block.chunks_exact(RGB_STRIDE as usize)) {
        let c: [f32; 3] =
            std::array::from_fn(|i| f32::from_le_bytes(rgb[i * 4..i * 4 + 4].try_into().unwrap()));
        if c.iter().all(|v| v.is_finite()) {
            *slot = c.map(|v| v.clamp(0.0, 1.0));
        }
    }
    palette
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    fn block(colours: &[[f32; 3]]) -> Vec<u8> {
        colours.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
    }

    #[test]
    fn framing_a_cluster_keeps_its_members_in_both_projections() {
        let bounds = geometry::Bounds { min: [-8.0, -4.0, -12.0], max: [5.0, 7.0, 14.0] };
        let aspect = 0.65;
        for ortho in [None, Some(geometry::Ortho { span: 120.0, near: 0.01, far: 240.0 })] {
            let from = geometry::Camera { pitch: 1.57, fov_y: 1.1, ortho, ..Default::default() };
            let to = frame_cluster(&from, &bounds, aspect);
            assert_eq!(to.target, bounds.center());
            assert_eq!(to.fov_y, from.fov_y);
            assert_eq!(to.ortho.is_some(), ortho.is_some());
            if let Some(o) = to.ortho { assert!(o.span < 60.0); }
            for corner in 0..8 {
                let [x, y, z] = std::array::from_fn(|i| if corner & (1 << i) == 0 { bounds.min[i] } else { bounds.max[i] });
                let [x, y, z, w] = geometry::transform(&to.view_proj(aspect), [x, y, z, 1.0]);
                assert!(x.abs() <= 0.81 * w && y.abs() <= 0.81 * w && (0.0..=w).contains(&z));
            }
        }
    }

    /// GO2: the map's team colours replace the stand-ins team by team; a
    /// team the map lacks, or a broken colour, keeps the shared default.
    #[test]
    fn the_map_palette_takes_the_maps_team_colours() {
        let stand_in = Palette::default();
        assert_eq!(palette_of(&[]), stand_in);
        let got = palette_of(&block(&[[0.5, 0.1, 0.1], [f32::NAN, 0.0, 0.0], [2.0, -1.0, 0.25]]));
        assert_eq!(got.teams[0], [0.5, 0.1, 0.1]);
        assert_eq!(got.teams[1], stand_in.teams[1]);
        assert_eq!(got.teams[2], [1.0, 0.0, 0.25]);
        assert_eq!(got.teams[3..], stand_in.teams[3..]);
        assert_eq!(got.neutral, stand_in.neutral);
        // More than eight colours: the ninth is no team.
        let many = palette_of(&block(&[[0.3; 3]; 9]));
        assert!(many.teams.iter().all(|c| *c == [0.3; 3]));
    }

    /// With no map open the palette is the shared default.
    #[test]
    fn no_map_draws_the_stand_ins() {
        let tags = crate::app::tag_doc::TagDoc::new(crate::app::tag_tests::registry());
        assert_eq!(map_palette(&tags), Palette::default());
    }
}
