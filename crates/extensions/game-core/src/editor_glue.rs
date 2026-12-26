//! The editor lease as a sample of world-space lines.
#![cfg(feature = "gpu")]

use std::sync::Arc;
use timeline::host_clock::Instant;

use agent::editor::{EditorLink, Emphasis, MarkFrame, Placed};
use agent_proto::editor::{MarkStyle, PlacementVertex};
use game_markers::hill_strip::{self, StripVertex};
use guest_layout::GuestMemory;
use gfx::world_lines::{Glow, ImageMarks, ImageValidity, LineStyle, TrisLayer, WorldLine, WorldTris};
use native_render::markers::HillVertex;

use crate::markers_world;

pub fn capture(link: &EditorLink, guest: &dyn GuestMemory) -> Option<Arc<dyn ImageMarks>> {
    let Some(frame) = link.capture_marks(guest, Instant::now) else {
        native_render::markers::publish_editor(None);
        markers_world::publish_editor_strips(None);
        return None;
    };
    // The placement markers go to the frame graph, which draws them in each
    // view with that view's camera, depth-tested against the scene
    // (`native_render::markers::Editor`). While it does, the window's line
    // pass leaves them out, so none is drawn twice and none without depth;
    // with the native renderer off, or before the graph has drawn, the
    // window draws them over the picture.
    let (placed_in_graph, glow) = publish_placed(link, guest, &frame);
    Some(Arc::new(EditorSample { link: link.clone(), frame, placed_in_graph, glow }))
}

#[derive(Debug)]
struct EditorSample {
    link: EditorLink,
    frame: MarkFrame,
    /// The frame graph draws the placements: the window does not.
    placed_in_graph: bool,
    /// The areas' boundaries as the window draws them.
    glow: Arc<Vec<PlacementVertex>>,
}

/// The placements as the frame graph takes them.
struct Converted {
    placed: Arc<Placed>,
    /// Whether the running map has a hill look, which the strips draw in.
    shader: bool,
    editor: Arc<native_render::markers::Editor>,
    /// The areas' strips, for the map's hill look; empty with none.
    strips: Arc<Vec<HillVertex>>,
    /// The upright glow of those areas, in a drawer with no hill look: the
    /// window always, and the frame graph on a map with no hill shader.
    glow: Arc<Vec<PlacementVertex>>,
}

impl Converted {
    fn of(placed: &Arc<Placed>, shader: bool) -> Self {
        let vertices = strip_vertices(placed);
        let glow: Vec<PlacementVertex> = vertices.iter().map(glow_vertex).collect();
        let strips = if shader { vertices.iter().map(markers_world::hill_vertex).collect() } else { Vec::new() };
        Self {
            placed: Arc::clone(placed),
            shader,
            editor: Arc::new(editor_of(placed, if shader { &[][..] } else { &glow[..] })),
            strips: Arc::new(strips),
            glow: Arc::new(glow),
        }
    }
}

/// The areas' strips as a triangle list.
fn strip_vertices(placed: &Placed) -> Vec<StripVertex> {
    placed
        .geometry
        .strips
        .iter()
        .flat_map(|s| {
            let colour = [s.color[0], s.color[1], s.color[2], s.alpha];
            let strip: Vec<StripVertex> = s
                .vertices
                .iter()
                .map(|&[x, y, z, u, v]| StripVertex { position: [x, y, z], uv: [u, v], colour })
                .collect();
            hill_strip::triangles(&strip)
        })
        .collect()
}

/// A strip's vertex as a fill's, which keeps its size.
fn glow_vertex(v: &StripVertex) -> PlacementVertex {
    let ([x, y, z], [r, g, b, a]) = (v.position, hill_strip::glow_colour(v));
    [x, y, z, x, y, z, r, g, b, a]
}

/// The last placements converted for the frame graph, by the geometry the
/// game holds and whether the map has a hill look: a camera move or a
/// renewal converts nothing.
static CONVERTED: std::sync::Mutex<Option<Converted>> = std::sync::Mutex::new(None);

/// Hands the frame's placements to the frame graph for as long as the
/// lease holds, or clears them. Whether the graph is drawing them, and the
/// areas' glow for the window while it is not.
fn publish_placed(link: &EditorLink, guest: &dyn GuestMemory, frame: &MarkFrame) -> (bool, Arc<Vec<PlacementVertex>>) {
    use native_render::markers;
    let expires = link.frame_mark_deadline(frame, Instant::now);
    let (Some(placed), Some(expires)) = (&frame.placed, expires) else {
        markers::publish_editor(None);
        markers_world::publish_editor_strips(None);
        return (false, Arc::default());
    };
    // The map's look is read once a map load, and only for an area.
    let shader = !placed.geometry.strips.is_empty() && markers_world::hill_look(guest).is_some();
    let mut held = CONVERTED.lock().unwrap_or_else(|e| e.into_inner());
    if held.as_ref().is_none_or(|c| !Arc::ptr_eq(&c.placed, placed) || c.shader != shader) {
        *held = Some(Converted::of(placed, shader));
    }
    let converted = held.as_ref().expect("converted above");
    markers::publish_editor(Some((Arc::clone(&converted.editor), expires)));
    markers_world::publish_editor_strips(Some(Arc::clone(&converted.strips)));
    (markers::editor_drawn_recently(), Arc::clone(&converted.glow))
}

/// The placements as the frame graph takes them: each triangle vertex with
/// its centre and RGBA, each wire segment two coloured points. `glow` goes
/// with the fills.
fn editor_of(placed: &Placed, glow: &[PlacementVertex]) -> native_render::markers::Editor {
    use native_render::markers::{Editor, EditorVertex, Vertex};
    let vertex = |v: &[f32; 10]| EditorVertex {
        position: [v[0], v[1], v[2]],
        center: [v[3], v[4], v[5]],
        colour: [v[6], v[7], v[8], v[9]],
    };
    let geometry = &placed.geometry;
    let widths = geometry
        .wires
        .iter()
        .flat_map(|group| std::iter::repeat_n(group.width, group.segments.len()))
        .collect();
    Editor {
        tris: geometry.fills.iter().chain(glow).chain(&geometry.glyphs).map(vertex).collect(),
        lines: geometry
            .wires
            .iter()
            .flat_map(|group| {
                let colour = [group.color[0], group.color[1], group.color[2], group.alpha];
                group
                    .segments
                    .iter()
                    .flatten()
                    .map(move |&position| Vertex { position, colour })
            })
            .collect(),
        widths,
    }
}

impl ImageMarks for EditorSample {
    fn validity(&self, now: &dyn Fn() -> Instant) -> Option<ImageValidity> {
        let expires = self.link.frame_mark_deadline(&self.frame, now)?;
        Some(ImageValidity::Lease {
            expires,
            generation: self.frame.generation(),
        })
    }

    fn lines(&self, visitor: &mut dyn FnMut(WorldLine<'_>)) {
        for shape in &self.frame.shapes {
            visitor(WorldLine {
                edges: &shape.edges,
                anchor: shape.anchor,
                color: shape.color,
                dashed: shape.style == Some(MarkStyle::Candidate),
                label: shape.label.as_deref(),
                style: line_style(shape.emphasis),
            });
        }
        // The placements' wires, a group to a look: drawn with the frame's
        // camera in the same present as the shapes above.
        for group in self.frame.placed.iter().filter(|_| !self.placed_in_graph).flat_map(|p| &p.geometry.wires) {
            visitor(WorldLine {
                edges: &group.segments,
                anchor: group.segments.first().map_or([0.0; 3], |edge| edge[0]),
                color: group.color,
                dashed: false,
                label: None,
                style: placement_wire_style(group.width, group.alpha),
            });
        }
    }

    fn tris(&self, visitor: &mut dyn FnMut(WorldTris<'_>)) {
        let Some(placed) = self.frame.placed.as_ref().filter(|_| !self.placed_in_graph) else { return };
        for (vertices, layer) in [
            (&placed.geometry.fills, TrisLayer::Fill),
            (&*self.glow, TrisLayer::Fill),
            (&placed.geometry.glyphs, TrisLayer::Glyph),
        ] {
            if !vertices.is_empty() {
                visitor(WorldTris { vertices, layer });
            }
        }
    }
}

/// A placement wire's look: its core width (pixels at 1080p) and alpha.
fn placement_wire_style(width: f32, alpha: f32) -> LineStyle {
    LineStyle { width, alpha, ..LineStyle::default() }
}

/// How a shape is drawn: a selection mark as a thin line, the gizmo's
/// handles heavier, a hot or active one heavier still and haloed.
fn line_style(emphasis: Emphasis) -> LineStyle {
    let (width, glow) = match emphasis {
        Emphasis::Plain => return LineStyle::default(),
        Emphasis::Gizmo => (2.5, None),
        Emphasis::Hot => (3.5, Some(Glow { width: 2.0, alpha: 0.3 })),
        Emphasis::Active => (4.0, Some(Glow { width: 3.0, alpha: 0.4 })),
    };
    LineStyle { width, glow, ..LineStyle::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Idle;

    impl agent::Reader for Idle {
        fn status(&mut self) -> agent::GameStatus {
            agent::GameStatus::default()
        }

        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(vec![])
        }
    }

    /// The placements the editor sent are the sample's wires (a line group
    /// to a look), fills and glyphs: the same world geometry at every frame.
    #[test]
    fn placements_are_the_samples_wire_groups_fills_and_glyphs() {
        let editor = EditorLink::default();
        let agent = agent::Agent::new();
        agent::editor::install_scene(&agent, Some(editor.clone()));
        let (send, recv) = std::sync::mpsc::sync_channel(1);
        let connection = agent.connect(send);
        let vertex = |x: f32| [x, 0.0, 0.0, x, 0.0, 0.0, 1.0, 0.5, 0.0, 0.25];
        let request = serde_json::json!({
            "jsonrpc": "2.0", "method": "editor.marks", "id": 1,
            "params": {"marks": [{
                "placements": {"rev": 1, "geometry": {
                    "fills": [vertex(0.0), vertex(1.0), vertex(2.0)],
                    "wires": [
                        {"color": [1.0, 0.0, 0.0], "alpha": 0.5, "width": 3.0,
                         "segments": [[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0]]]},
                        {"color": [0.0, 1.0, 0.0], "alpha": 1.0, "width": 1.0,
                         "segments": [[[5.0, 0.0, 0.0], [6.0, 0.0, 0.0]]]}
                    ],
                    "glyphs": [vertex(3.0), vertex(4.0), vertex(5.0), vertex(6.0), vertex(7.0), vertex(8.0)]
                }},
                "color": [1.0, 1.0, 1.0]
            }]}
        });
        agent.submit(connection, &request.to_string());
        agent.on_tick(&mut Idle);
        let reply: serde_json::Value = serde_json::from_str(&recv.try_recv().unwrap()).unwrap();
        assert_eq!(reply["result"]["held"], 1, "{reply}");

        let guest = guest_layout::FlatMemory::new(0, 0);
        let sample = capture(&editor, &guest).expect("a held set is a sample");
        let mut groups = Vec::new();
        sample.lines(&mut |line| groups.push((line.edges.len(), line.style.width, line.style.alpha, line.color)));
        assert_eq!(groups, [(2, 3.0, 0.5, [1.0, 0.0, 0.0]), (1, 1.0, 1.0, [0.0, 1.0, 0.0])]);
        let mut tris = Vec::new();
        sample.tris(&mut |t| tris.push((t.layer, t.vertices.len())));
        assert_eq!(tris, [(TrisLayer::Fill, 3), (TrisLayer::Glyph, 6)]);

        // The frame graph has them too, for the lease, converted for it: six
        // vertices of tris, two a segment of lines.
        let held = native_render::markers::published_editor(Instant::now()).expect("published for the graph");
        assert_eq!((held.tris.len(), held.lines.len()), (9, 6));
        assert_eq!(held.tris[3].center, [3.0, 0.0, 0.0]);
        assert_eq!(held.lines[0].colour, [1.0, 0.0, 0.0, 0.5]);
        let again = capture(&editor, &guest).unwrap();
        let mut count = 0;
        again.lines(&mut |_| count += 1);
        assert_eq!(count, 2, "the window draws them until the graph has");
        // Once the graph has drawn them, the window leaves them out, and a
        // renewal converts nothing again.
        native_render::markers::note_editor_drawn();
        let handed = capture(&editor, &guest).unwrap();
        let (mut lines, mut faces) = (0, 0);
        handed.lines(&mut |_| lines += 1);
        handed.tris(&mut |_| faces += 1);
        assert_eq!((lines, faces), (0, 0));
        let held_again = native_render::markers::published_editor(Instant::now()).unwrap();
        assert!(Arc::ptr_eq(&held, &held_again));
    }

    /// An area's strip draws in the map's hill shader, and never twice: a
    /// map with none has an upright glow among the fills in its place,
    /// brightest at the ground.
    #[test]
    fn an_areas_strip_is_the_maps_material_or_an_upright_glow() {
        use agent_proto::editor::{PlacementGeometry, PlacementStrip};
        let column = |x: f32, u: f32| [[x, 0.0, 1.0, u, 1.0], [x, 0.0, 1.5, u, 0.0]];
        let geometry = PlacementGeometry {
            fills: vec![[0.5; 10]; 3],
            strips: vec![PlacementStrip {
                color: [1.0, 1.0, 1.0],
                alpha: 1.0,
                vertices: [column(0.0, 0.0), column(1.0, -1.0), column(2.0, -2.0)].concat(),
            }],
            ..Default::default()
        };
        let placed = Arc::new(Placed { rev: 1, geometry });

        let lit = Converted::of(&placed, true);
        assert_eq!(lit.strips.len(), 4 * 3, "two quads");
        assert_eq!((lit.strips[2].position, lit.strips[2].uv), ([1.0, 0.0, 1.0], [-1.0, 1.0]));
        assert_eq!(lit.strips[0].colour, [1.0; 4]);
        assert_eq!(lit.editor.tris.len(), 3, "the fills alone");

        let plain = Converted::of(&placed, false);
        assert!(plain.strips.is_empty());
        assert_eq!(plain.editor.tris.len(), 3 + 12);
        let (ground, top) = (plain.editor.tris[3], plain.editor.tris[4]);
        assert_eq!(ground.colour, [1.0, 1.0, 1.0, game_markers::look::BOUNDARY_WALL_OF_STRIP]);
        assert_eq!(top.colour, [1.0, 1.0, 1.0, 0.0]);
        assert_eq!(ground.center, ground.position, "it keeps its size");
        assert_eq!(plain.glow, lit.glow, "the window has no shader on either map");
    }

    #[test]
    fn a_gizmo_handle_is_heavier_when_hot_and_heavier_again_when_held() {
        assert_eq!(line_style(Emphasis::Plain), LineStyle::default());
        let [rest, hot, held] = [Emphasis::Gizmo, Emphasis::Hot, Emphasis::Active].map(line_style);
        assert!(rest.width > LineStyle::default().width);
        assert!(hot.width > rest.width && held.width > hot.width);
        assert!(rest.glow.is_none() && hot.glow.is_some() && held.glow.is_some());
    }
}
