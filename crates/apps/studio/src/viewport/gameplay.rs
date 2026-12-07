//! The gameplay annotations over the level (docs/apps/studio/view-gameplay-objects.md,
//! GO1): the shown markers, volumes and model boxes indexed once per
//! placement upload, and packed again on their own when only the hover or
//! the selected volume changes.
use std::collections::BTreeSet;

use scenario_edit::gameplay_view::{self, Annotation, Target};
use scenario_edit::layers::LayerId;
use scenario_edit::marker_view::{Placed, game_markers::Palette};
use scenario_edit::render::Viewport;
use scenario_edit::{BlockKind, Session, geometry};

use crate::app::App;

/// Known markers, model bounds and a location glyph for each remaining row.
/// Live-linked placements keep a location glyph at their authored position.
pub(crate) fn index(
    app: &App,
    placed: Vec<Placed>,
    shown: &[geometry::Marker],
    linked: &BTreeSet<(BlockKind, usize)>,
) -> Vec<Annotation> {
    let session = &app.session;
    let bounds: Vec<(geometry::Marker, geometry::Bounds)> = shown
        .iter()
        .filter(|m| !linked.contains(&(m.block, m.index)))
        .filter_map(|m| Some((*m, session.placement_bounds(m)?)))
        .collect();
    let mut index = gameplay_view::index(placed, &bounds, &app.layers);
    if app.layers.visible(LayerId::Markers) {
        let handled: BTreeSet<_> = index.iter().flat_map(|a| a.members.iter().copied()).collect();
        for m in shown {
            let row = (m.block, m.index);
            if handled.contains(&row) {
                continue;
            }
            let team = geometry::Gameplay::of(session.scenario(), m)
                .team
                .and_then(|t| t.try_into().ok());
            index.push(Annotation::fallback(*m, team));
        }
    }
    index
}

/// Pack `index` in its states (the selection, the selected volume, the
/// pointer's target) with the plates turned to `eye`, and upload it.
pub(crate) fn upload(
    vp: &mut Viewport,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    app: &App,
    index: &[Annotation],
    eye: geometry::Vec3,
    hover: Option<Target>,
) {
    let session = &app.session;
    let batches = gameplay_view::pack_selection(
        index,
        &map_palette(&app.tags),
        Some(eye),
        &session.selection(),
        session.selected_volume(),
        hover,
    );
    vp.set_gameplay(device, queue, &batches);
}

/// What the pointer's ray names: the placement the viewport would pick,
/// else the trigger volume.
pub(crate) fn hover_target(
    session: &Session,
    ray: &geometry::Ray,
    layers: &scenario_edit::layers::Layers,
    linked: &BTreeSet<(BlockKind, usize)>,
) -> Option<Target> {
    if let Some((block, index)) = session.pick_visible_linked(ray, layers, linked) {
        return Some(Target::Placement(block, index));
    }
    session.pick_volume(ray, layers).map(Target::Volume)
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
