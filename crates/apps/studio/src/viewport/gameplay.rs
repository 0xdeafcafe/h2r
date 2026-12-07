//! Map-dependent annotation inputs, shared by the window and snapshots.
use std::collections::{BTreeMap, BTreeSet};

use scenario_edit::gameplay_view::{self, Annotation, Shape, Target};
use scenario_edit::layers::{LayerId, Layers};
use scenario_edit::marker_view::{self, Placed, game_markers::Palette};
use scenario_edit::{BlockKind, Session, geometry};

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
        let data: BTreeMap<_, _> = markers.iter().map(|m| {
            let row = (m.block, m.index);
            let fields = geometry::Gameplay::of(session.scenario(), m);
            if let Some(team) = fields.team.filter(|t| (0..8).contains(t)) {
                teams.insert(row, team as u8);
            }
            (row, fields)
        }).collect();
        let placed = marker_view::placed_with(
            markers,
            |m| data[&(m.block, m.index)],
            |m| session.scenario()
                .and_then(|s| s.object_tag(m.block, m.index))
                .map_or(marker_view::game_markers::Item::Equipment, |r| marker_view::item_of_group(r.group.0)),
            |m| session.has_placement_model(m),
            session.volumes(),
            |m| session.marker_area(m),
        );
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

/// World picking keeps model intersections and restricts glyph hits to the
/// annotation geometry that the current projection actually draws.
pub(super) fn pick(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    linked: &BTreeSet<Row>,
    projected: Option<&gameplay_view::Projected>,
) -> Option<Row> {
    session.pick_filtered_linked(ray, layers, linked, |b, i| {
        projected.is_none_or(|p| p.glyph_visible(Target::Placement(b, i)))
    })
}

pub(super) fn pick_volume(
    session: &Session,
    ray: &geometry::Ray,
    layers: &Layers,
    projected: Option<&gameplay_view::Projected>,
) -> Option<usize> {
    session.pick_filtered_volume(ray, layers, |i| {
        projected.is_none_or(|p| p.glyph_visible(Target::Volume(i)))
    })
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

/// The open map's marker palette (docs/apps/studio/view-gameplay-objects.md,
/// "Colour"): its multiplayer globals' team colours, the colours the game
/// gives Forge's markers, over the shared stand-ins
/// (`game_markers::look::TEAMS`) for a team the map has none for.
/// `Palette::default()` with no map or no team colours.
pub(crate) fn map_palette(tags: &crate::app::tag_doc::TagDoc) -> Palette {
    palette_of(&map_team_colours(tags).unwrap_or_default())
}

/// The bytes of the map's team colour block, or `None` where a link of
/// the chain (globals, multiplayer globals, its universal element) is
/// missing.
fn map_team_colours(tags: &crate::app::tag_doc::TagDoc) -> Option<Vec<u8>> {
    use map::{FourCC, TagId};
    let matg = tags.tags().iter().find(|t| t.group == FourCC(*b"matg"))?;
    let datum = tags.read(matg.id, matg.address.checked_add(MATG_MULTIPLAYER_GLOBALS_DATUM)?, 4)?;
    let mulg = tags.tag(TagId(u32::from_le_bytes(datum.try_into().ok()?)))?;
    if mulg.group != FourCC(*b"mulg") {
        return None;
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn block(colours: &[[f32; 3]]) -> Vec<u8> {
        colours.iter().flatten().flat_map(|v| v.to_le_bytes()).collect()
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
