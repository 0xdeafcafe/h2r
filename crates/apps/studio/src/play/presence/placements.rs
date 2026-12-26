//! The placements' markers as an `editor.marks` entry
//! (docs/apps/studio/game-view.md, "The placements' markers are the game's"):
//! the glyphs, fills, volume wires and the areas' strips
//! `scenario_edit::gameplay_view` packs,
//! in world space and with no camera in them, so they change only when the
//! placements, the layers, the selection or the palette do. The viewport
//! makes them (`viewport::picture_marks`) and leaves them in [`Published`];
//! `play::presence` sends them with a revision, the geometry once and the
//! revision alone after, and the game draws them in the same present as the
//! level, with the frame's camera.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agent_proto::editor::{
    Mark, MarkGeometry, MarkPlacements, PLACEMENT_GROUPS_MAX, PLACEMENT_SEGMENTS_MAX, PLACEMENT_VERTICES_MAX,
    PlacementGeometry, PlacementStrip, PlacementWires,
};
use scenario_edit::gameplay_view::Batches;
use scenario_edit::marker_view::game_markers::hill_strip::StripVertex;
use timeline::host_clock::Instant;

/// Published geometry older than this is not what the panel still draws.
const FRESH: Duration = Duration::from_millis(250);

/// The geometry the game is sent, and the revision that names it.
#[derive(Debug, PartialEq)]
pub(crate) struct Placed {
    pub rev: u64,
    pub geometry: PlacementGeometry,
}

fn unit(n: f32) -> f32 {
    n.clamp(0.0, 1.0)
}

/// The strips a list of `hill_strip::triangles` was made from, one to an
/// area and colour: a third of the vertices to send. A strip with a number
/// that is not finite is left out.
fn strips_of(list: &[StripVertex]) -> Vec<PlacementStrip> {
    let wire = |v: &StripVertex| {
        let ([x, y, z], [s, t]) = (v.position, v.uv);
        [x, y, z, s, t]
    };
    let mut out: Vec<PlacementStrip> = Vec::new();
    let mut last: Option<&[StripVertex]> = None;
    for t in list.chunks_exact(3) {
        // Each triangle shares its first two corners with the one before.
        let goes_on = last.is_some_and(|before| before[1..] == t[..2]);
        match out.last_mut().filter(|_| goes_on) {
            Some(strip) => strip.vertices.push(wire(&t[2])),
            None => {
                let [r, g, b, alpha] = t[0].colour.map(unit);
                out.push(PlacementStrip { color: [r, g, b], alpha, vertices: t.iter().map(wire).collect() });
            }
        }
        last = Some(t);
    }
    out.retain(|s| s.vertices.iter().flatten().all(|n| n.is_finite()));
    out
}

/// The wire geometry of `batches`: the fills, the wires grouped by look (one
/// line group in the game each), the glyphs and the areas' strips. A vertex,
/// wire or strip with a number that is not finite is left out.
pub(crate) fn pack(batches: &Batches) -> PlacementGeometry {
    let vertices = |list: &[scenario_edit::marker_view::Vertex]| -> Vec<[f32; 10]> {
        list.chunks_exact(3)
            .filter(|t| t.iter().all(|v| v.position.iter().chain(&v.center).all(|n| n.is_finite())))
            .flatten()
            .map(|v| {
                let [px, py, pz] = v.position;
                let [cx, cy, cz] = v.center;
                [px, py, pz, cx, cy, cz, unit(v.color[0]), unit(v.color[1]), unit(v.color[2]), unit(v.alpha)]
            })
            .collect()
    };
    let mut groups: BTreeMap<[u32; 5], Vec<[[f32; 3]; 2]>> = BTreeMap::new();
    for wire in &batches.wires {
        let (a, b) = ([wire.a[0], wire.a[1], wire.a[2]], [wire.b[0], wire.b[1], wire.b[2]]);
        let width = wire.width().max(1.0);
        if !a.iter().chain(&b).chain([&width]).all(|n| n.is_finite()) {
            continue;
        }
        let key = [
            unit(wire.color[0]).to_bits(),
            unit(wire.color[1]).to_bits(),
            unit(wire.color[2]).to_bits(),
            unit(wire.color[3]).to_bits(),
            width.to_bits(),
        ];
        groups.entry(key).or_default().push([a, b]);
    }
    PlacementGeometry {
        fills: vertices(&batches.fills),
        wires: groups
            .into_iter()
            .map(|(key, segments)| {
                let [r, g, b, alpha, width] = key.map(f32::from_bits);
                PlacementWires { color: [r, g, b], alpha, width, segments }
            })
            .collect(),
        glyphs: vertices(&batches.glyphs),
        strips: strips_of(&batches.hill),
    }
}

/// `base` with `extras` after it (the overlays' marks,
/// `viewport::world_marks`), within the counts the game accepts: what does
/// not fit is left off the end of `extras`, whole triangles only. The strips
/// are `base`'s: no overlay has any.
pub(crate) fn merge(base: &PlacementGeometry, extras: &PlacementGeometry) -> PlacementGeometry {
    let mut out = base.clone();
    for (list, more) in [(&mut out.fills, &extras.fills), (&mut out.glyphs, &extras.glyphs)] {
        let room = PLACEMENT_VERTICES_MAX.saturating_sub(list.len()) / 3 * 3;
        list.extend_from_slice(&more[..room.min(more.len() / 3 * 3)]);
    }
    let mut segments: usize = out.wires.iter().map(|g| g.segments.len()).sum();
    for group in &extras.wires {
        let left = PLACEMENT_SEGMENTS_MAX.saturating_sub(segments);
        if out.wires.len() >= PLACEMENT_GROUPS_MAX || left == 0 {
            break;
        }
        let take = group.segments.len().min(left);
        segments += take;
        out.wires.push(PlacementWires {
            color: group.color,
            alpha: group.alpha,
            width: group.width,
            segments: group.segments[..take].to_vec(),
        });
    }
    out
}

/// The `editor.marks` entry for revision `rev`: with `geometry` it carries
/// the geometry, without it the revision alone, for a game that holds it.
pub(crate) fn mark(rev: u64, geometry: Option<&Placed>) -> Mark {
    Mark {
        geometry: MarkGeometry::Placements(MarkPlacements {
            rev,
            geometry: geometry.map(|placed| placed.geometry.clone()),
        }),
        // Not used: the geometry carries its own colours.
        color: [1.0; 3],
        style: None,
        label: None,
        xray: None,
    }
}

/// Where the panel leaves the placements' markers it made for
/// `play::presence`, and what presence tells the panel: whether the game
/// draws them.
#[derive(Debug, Default)]
pub(crate) struct Published {
    seen: Option<(Instant, Arc<Placed>)>,
    by_game: AtomicBool,
}

impl Published {
    /// The panel made `placed` and drew this frame.
    pub(crate) fn show(&mut self, placed: &Arc<Placed>, now: Instant) {
        self.seen = Some((now, placed.clone()));
    }

    /// The markers the panel is drawing at `now`, if any.
    pub(crate) fn current(&self, now: Instant) -> Option<Arc<Placed>> {
        self.seen
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < FRESH)
            .map(|(_, placed)| placed.clone())
    }

    /// Whether the game has the markers it was sent: the panel then draws
    /// none of them over the picture, and keeps the hit-test and the
    /// selection's caption.
    pub(crate) fn drawn_by_game(&self) -> bool {
        self.by_game.load(Ordering::Relaxed)
    }

    pub(crate) fn set_drawn_by_game(&self, drawn: bool) {
        self.by_game.store(drawn, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use scenario_edit::gameplay_view::Wire;
    use scenario_edit::marker_view::Vertex;

    use super::*;

    fn vertex(at: [f32; 3], color: [f32; 3], alpha: f32) -> Vertex {
        Vertex { position: at, normal: [0.0, 0.0, 1.0], color, alpha, center: [1.0, 2.0, 3.0] }
    }

    #[test]
    fn the_batches_pack_to_world_geometry_with_wires_grouped_by_look() {
        let red = [1.0, 0.0, 0.0];
        let batches = Batches {
            fills: vec![vertex([0.0; 3], red, 0.25); 3],
            glyphs: vec![vertex([4.0, 5.0, 6.0], red, 1.0); 6],
            wires: vec![
                Wire::new([0.0; 3], [1.0, 0.0, 0.0], red, 1.0, 2.0),
                Wire::new([1.0, 0.0, 0.0], [1.0, 1.0, 0.0], red, 1.0, 2.0),
                Wire::new([0.0; 3], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], 0.5, 3.0),
            ],
            ..Batches::default()
        };
        let geometry = pack(&batches);
        assert!(geometry.check().is_ok());
        assert_eq!((geometry.fills.len(), geometry.glyphs.len()), (3, 6));
        assert_eq!(geometry.fills[0], [0.0, 0.0, 0.0, 1.0, 2.0, 3.0, 1.0, 0.0, 0.0, 0.25]);
        assert_eq!(geometry.wires.len(), 2, "two looks, two groups");
        let counts: Vec<usize> = geometry.wires.iter().map(|g| g.segments.len()).collect();
        assert_eq!(counts.iter().sum::<usize>(), 3);
        assert!(counts.contains(&2));
        assert!(geometry.wires.iter().any(|g| g.width == 3.0 && g.alpha == 0.5 && g.color == [0.0, 1.0, 0.0]));
    }

    #[test]
    fn a_broken_triangle_or_wire_is_left_out_not_sent() {
        let mut bad = vertex([0.0; 3], [1.0; 3], 1.0);
        bad.position[0] = f32::NAN;
        let batches = Batches {
            glyphs: [vec![bad; 3], vec![vertex([1.0; 3], [1.0; 3], 1.0); 3]].concat(),
            wires: vec![Wire::new([f32::INFINITY, 0.0, 0.0], [0.0; 3], [1.0; 3], 1.0, 2.0)],
            ..Batches::default()
        };
        let geometry = pack(&batches);
        assert_eq!(geometry.glyphs.len(), 3);
        assert!(geometry.wires.is_empty());
        assert!(geometry.check().is_ok());
    }

    /// Two areas' triangles go as the two strips they were made from, each
    /// in its colour, and come back as the same triangles.
    #[test]
    fn the_areas_strips_are_sent_as_strips_and_make_the_same_triangles() {
        use scenario_edit::marker_view::game_markers::hill_strip::triangles;
        let column = |x: f32, u: f32, colour: [f32; 4]| {
            [(0.0, 1.0), (0.5, 0.0)].map(|(z, v)| StripVertex { position: [x, 0.0, z], uv: [u, v], colour })
        };
        let area = |x: f32, colour: [f32; 4]| -> Vec<StripVertex> {
            (0..5).flat_map(|i| column(x + i as f32, -(i as f32), colour)).collect()
        };
        let areas = [area(0.0, [0.5, 0.5, 0.5, 1.0]), area(20.0, [1.0, 0.0, 0.0, 0.75])];
        let hill: Vec<StripVertex> = areas.iter().flat_map(|a| triangles(a)).collect();
        let geometry = pack(&Batches { hill: hill.clone(), ..Batches::default() });
        assert!(geometry.check().is_ok() && !geometry.is_empty());
        assert_eq!(geometry.strips.len(), 2);
        assert_eq!(geometry.strips.iter().map(|s| s.vertices.len()).collect::<Vec<_>>(), [10, 10]);
        assert_eq!((geometry.strips[1].color, geometry.strips[1].alpha), ([1.0, 0.0, 0.0], 0.75));
        let back: Vec<StripVertex> = geometry
            .strips
            .iter()
            .flat_map(|s| {
                let [r, g, b] = s.color;
                let strip: Vec<StripVertex> = s
                    .vertices
                    .iter()
                    .map(|&[x, y, z, u, v]| StripVertex { position: [x, y, z], uv: [u, v], colour: [r, g, b, s.alpha] })
                    .collect();
                triangles(&strip)
            })
            .collect();
        assert_eq!(back, hill);

        let mut broken = hill;
        broken[0].position[0] = f32::NAN;
        let geometry = pack(&Batches { hill: broken, ..Batches::default() });
        assert_eq!(geometry.strips.len(), 1, "the broken area alone is left out");
    }

    #[test]
    fn extras_follow_the_base_and_stop_at_the_counts_the_game_accepts() {
        let v = [0.0; 10];
        let group = |n: usize| PlacementWires { color: [1.0; 3], alpha: 1.0, width: 1.0, segments: vec![[[0.0; 3]; 2]; n] };
        let strip = PlacementStrip { color: [0.5; 3], alpha: 1.0, vertices: vec![[0.0; 5]; 4] };
        let base = PlacementGeometry { fills: vec![v; 3], wires: vec![group(2)], glyphs: vec![v; 6], strips: vec![strip] };
        let extras = PlacementGeometry { fills: vec![v; 6], wires: vec![group(3)], glyphs: vec![v; 3], strips: Vec::new() };
        let merged = merge(&base, &extras);
        assert_eq!((merged.fills.len(), merged.glyphs.len(), merged.wires.len()), (9, 9, 2));
        assert_eq!(merged.strips, base.strips, "the areas keep their strips");
        assert!(merged.check().is_ok());
        assert_eq!(merge(&base, &PlacementGeometry::default()), base);

        // The base holds all but a triangle and a segment: the extras are cut
        // to what is left.
        let full = PlacementGeometry {
            fills: vec![v; PLACEMENT_VERTICES_MAX - 3],
            wires: vec![group(PLACEMENT_SEGMENTS_MAX - 1)],
            ..PlacementGeometry::default()
        };
        let merged = merge(&full, &extras);
        assert_eq!(merged.fills.len(), PLACEMENT_VERTICES_MAX);
        assert_eq!(merged.wires.iter().map(|g| g.segments.len()).sum::<usize>(), PLACEMENT_SEGMENTS_MAX);
        assert!(merged.check().is_ok());
    }

    #[test]
    fn the_mark_carries_the_geometry_once_and_the_revision_after() {
        let placed = Placed { rev: 5, geometry: PlacementGeometry::default() };
        let full = serde_json::to_value(mark(5, Some(&placed))).unwrap();
        assert_eq!(full["placements"]["rev"], 5);
        assert!(full["placements"].get("geometry").is_some());
        let bare = serde_json::to_value(mark(5, None)).unwrap();
        assert_eq!(bare["placements"]["rev"], 5);
        assert!(bare["placements"].get("geometry").is_none());
    }

    #[test]
    fn published_markers_go_stale_when_the_panel_stops_drawing_them() {
        let mut published = Published::default();
        let placed = Arc::new(Placed { rev: 1, geometry: PlacementGeometry::default() });
        let now = Instant::now();
        assert!(published.current(now).is_none());
        published.show(&placed, now);
        assert_eq!(published.current(now + FRESH / 2).map(|p| p.rev), Some(1));
        assert!(published.current(now + FRESH).is_none());
        assert!(!published.drawn_by_game());
        published.set_drawn_by_game(true);
        assert!(published.drawn_by_game());
    }
}
