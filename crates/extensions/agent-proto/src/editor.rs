//! The paired editor's presentation methods (docs/apps/studio/agent-api/agent-api.md).
//! Hosts list the methods they register in `session.methods`.

use serde::{Deserialize, Serialize};

pub mod method {
    pub const LINK: &str = "editor.link";
    pub const FOCUS: &str = "editor.focus";
    pub const MARKS: &str = "editor.marks";
    /// Opens the game's own pause menu (a Start press the editor gate lets through).
    pub const PAUSE_MENU: &str = "editor.pause_menu";
    /// Takes the controller from the game, or gives it back.
    pub const CONTROLLER: &str = "editor.controller";
}

/// Whether the editor has this machine's controller (`editor.controller`):
/// it flies the editor's camera over a game that would read the same one.
/// The pad gate hides every controller from the guest meanwhile. The editor
/// says so again while it has it, so an editor that is gone never leaves the
/// game without one.
pub mod controller {
    use std::sync::Mutex;
    use std::time::Duration;

    use timeline::host_clock::Instant;

    /// How long the editor has it after it last said so.
    pub const LAPSE: Duration = Duration::from_secs(3);

    static TAKEN: Mutex<Option<Instant>> = Mutex::new(None);

    /// The editor takes it, or gives it back.
    pub fn take(editor: bool) {
        *TAKEN.lock().unwrap_or_else(|e| e.into_inner()) = editor.then(Instant::now);
    }

    /// The editor has it.
    pub fn taken() -> bool {
        TAKEN.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|at| at.elapsed() < LAPSE)
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_editor_has_it_until_it_gives_it_back_or_stops_saying_so() {
            assert!(!taken());
            take(true);
            assert!(taken());
            take(false);
            assert!(!taken());
            *TAKEN.lock().unwrap() = Some(Instant::now() - LAPSE - Duration::from_millis(1));
            assert!(!taken(), "an editor that is gone");
        }
    }
}

/// A request for the game's own pause menu in an editor-mode game, where
/// the pad gate hides Start from the guest (`editor.pause_menu`, the Quest
/// app's Game menu row, Studio's Pause menu button). The gate takes the
/// request ([`take`]) and lets a short Start press through to one pad.
pub mod pause_menu {
    use std::sync::Mutex;
    use std::time::{Duration};
use timeline::host_clock::Instant;

    /// Pad polls a request holds Start down for: long enough for the game's
    /// edge read, short enough that the menu is not closed again by it.
    pub const POLLS: u8 = 3;
    /// A request that found no pad to press lapses after this long.
    pub const LAPSE: Duration = Duration::from_secs(2);

    static ASK: Mutex<Option<(Instant, u8)>> = Mutex::new(None);

    /// Asks for the pause menu: the next [`POLLS`] pad polls carry a Start press.
    pub fn ask() {
        *ASK.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), POLLS));
    }

    /// One pad poll of the gate: whether Start is held down in it.
    pub fn take() -> bool {
        let mut ask = ASK.lock().unwrap_or_else(|e| e.into_inner());
        match ask.take() {
            Some((at, left)) if at.elapsed() < LAPSE => {
                if left > 1 {
                    *ask = Some((at, left - 1));
                }
                true
            }
            _ => false,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_request_holds_start_a_few_polls_then_lets_go_and_lapses() {
            assert!(!take(), "nothing asked, nothing pressed");
            ask();
            assert_eq!((0..10).filter(|_| take()).count(), POLLS as usize);
            assert!(!take());
            *ASK.lock().unwrap() = Some((Instant::now() - LAPSE - Duration::from_millis(1), POLLS));
            assert!(!take(), "a request nobody took lapses");
        }
    }
}

/// The pid of the editor that started this game (`h2 play --editor`,
/// docs/apps/studio/game-view.md, "Own mode"). The game ends when that
/// process is gone, so a game an editor owns never outlives it.
pub const PARENT_ENV: &str = "H2_EDITOR_PID";

pub const MAX_MARKS: usize = 256;
pub const LINK_TTL_MS: u64 = 3000;
pub const TTL_MS_RANGE: std::ops::RangeInclusive<u64> = 500..=10000;
pub const TEXT_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    View,
    Edit,
    Blocked,
}

/// Set a plate with `editor` and `mode`, or send only `{"clear": true}`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkParams {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub editor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkResult {
    pub shown: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Milliseconds until expiry at the time of the answer, or zero when cleared or refused.
    pub expires_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FocusResult {
    pub focused: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mark {
    #[serde(flatten)]
    pub geometry: MarkGeometry,
    pub color: [f32; 3],
    #[serde(skip_serializing_if = "Option::is_none")]
    pub style: Option<MarkStyle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xray: Option<bool>,
}

impl<'de> Deserialize<'de> for Mark {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            #[serde(default, deserialize_with = "present")]
            object: Option<String>,
            #[serde(default, rename = "box", deserialize_with = "present")]
            bounds: Option<MarkBox>,
            #[serde(default, deserialize_with = "present")]
            point: Option<[f32; 3]>,
            #[serde(default, deserialize_with = "present")]
            gizmo: Option<MarkGizmo>,
            #[serde(default, deserialize_with = "present")]
            placements: Option<MarkPlacements>,
            color: [f32; 3],
            style: Option<MarkStyle>,
            label: Option<String>,
            xray: Option<bool>,
        }

        // A geometry key must carry a value when it is present.
        fn present<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
            deserializer: D,
        ) -> Result<Option<T>, D::Error> {
            T::deserialize(deserializer).map(Some)
        }

        let fields = Fields::deserialize(deserializer)?;
        let geometry = match (fields.object, fields.bounds, fields.point, fields.gizmo, fields.placements) {
            (Some(id), None, None, None, None) => MarkGeometry::Object(id),
            (None, Some(bounds), None, None, None) => MarkGeometry::Box(bounds),
            (None, None, Some(point), None, None) => MarkGeometry::Point(point),
            (None, None, None, Some(gizmo), None) => MarkGeometry::Gizmo(gizmo),
            (None, None, None, None, Some(placements)) => MarkGeometry::Placements(placements),
            _ => {
                return Err(serde::de::Error::custom(
                    "mark needs exactly one of object, box, point, gizmo or placements",
                ));
            }
        };
        Ok(Self {
            geometry,
            color: fields.color,
            style: fields.style,
            label: fields.label,
            xray: fields.xray,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkGeometry {
    /// An eight-digit hex object handle.
    Object(String),
    Box(MarkBox),
    Point([f32; 3]),
    /// The editor's transform gizmo, drawn by the game in world space.
    Gizmo(MarkGizmo),
    /// The editor's placement markers, drawn by the game in world space.
    Placements(MarkPlacements),
}

/// The most vertices of the fills, and of the glyphs, a
/// [`PlacementGeometry`] carries (a triangle is three).
pub const PLACEMENT_VERTICES_MAX: usize = 600_000;
/// The most wire segments, all groups together, a [`PlacementGeometry`] carries.
pub const PLACEMENT_SEGMENTS_MAX: usize = 300_000;
/// The most wire groups a [`PlacementGeometry`] carries.
pub const PLACEMENT_GROUPS_MAX: usize = 4096;
/// The most strips a [`PlacementGeometry`] carries, and the most vertices in
/// all of them together.
pub const PLACEMENT_STRIPS_MAX: usize = 4096;
pub const PLACEMENT_STRIP_VERTICES_MAX: usize = 200_000;

/// One vertex of a placement triangle, as ten numbers: position (3), centre
/// (3), colour (3) and straight alpha (1). A glyph grows with its distance
/// from the eye about its centre (`scenario_edit::geometry::glyph_scale`); a
/// vertex of geometry that keeps its size has its position as its centre.
pub type PlacementVertex = [f32; 10];

/// The placements' markers and volumes in world space, independent of any
/// camera (what `scenario_edit::gameplay_view::pack_selection` packs). `rev`
/// names the geometry. An entry with `rev` alone (no `geometry`) asks the
/// game to keep drawing the geometry it holds for `rev`; a game that does
/// not hold it refuses the entry by index, and the editor sends the geometry.
/// The geometry travels when the marks change, never when the camera moves.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkPlacements {
    pub rev: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geometry: Option<PlacementGeometry>,
}

/// A group of wire segments sharing one look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementWires {
    pub color: [f32; 3],
    pub alpha: f32,
    /// The core width, in pixels at 1080p.
    pub width: f32,
    pub segments: Vec<[[f32; 3]; 2]>,
}

/// The boundary of one game type area (a hill, a goal, a territory), which
/// the game draws with the hill shader of the map it runs, or as a plain
/// upright glow when that map has none. A triangle strip in one colour.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementStrip {
    pub color: [f32; 3],
    /// How bright the shader draws it.
    pub alpha: f32,
    /// Position (3) and texture coordinate (2). The second coordinate is 1
    /// at the ground and 0 at the top; the game scrolls the first.
    pub vertices: Vec<[f32; 5]>,
}

/// The gameplay view's three batches, drawn in this order: translucent
/// fills, wires, then glyphs; and the areas' boundaries in the map's own
/// material.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlacementGeometry {
    /// A triangle list.
    pub fills: Vec<PlacementVertex>,
    pub wires: Vec<PlacementWires>,
    /// A triangle list.
    pub glyphs: Vec<PlacementVertex>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strips: Vec<PlacementStrip>,
}

impl PlacementGeometry {
    /// Whether it draws nothing.
    pub fn is_empty(&self) -> bool {
        self.fills.is_empty()
            && self.glyphs.is_empty()
            && self.strips.is_empty()
            && self.wires.iter().all(|g| g.segments.is_empty())
    }

    /// Checks the counts, that every number is finite, and that every
    /// colour and alpha is in 0 to 1.
    pub fn check(&self) -> Result<(), String> {
        for (name, list) in [("fills", &self.fills), ("glyphs", &self.glyphs)] {
            if list.len() % 3 != 0 || list.len() > PLACEMENT_VERTICES_MAX {
                return Err(format!(
                    "placement {name} must be whole triangles, at most {PLACEMENT_VERTICES_MAX} vertices"
                ));
            }
            let ok = |v: &PlacementVertex| {
                v.iter().all(|n| n.is_finite()) && v[6..].iter().all(|n| (0.0..=1.0).contains(n))
            };
            if !list.iter().all(ok) {
                return Err(format!("placement {name} need finite numbers and colours in 0..=1"));
            }
        }
        let segments: usize = self.wires.iter().map(|g| g.segments.len()).sum();
        if self.wires.len() > PLACEMENT_GROUPS_MAX || segments > PLACEMENT_SEGMENTS_MAX {
            return Err(format!(
                "placement wires are limited to {PLACEMENT_GROUPS_MAX} groups and {PLACEMENT_SEGMENTS_MAX} segments"
            ));
        }
        let ok = |g: &PlacementWires| {
            g.color.iter().chain([&g.alpha]).all(|n| (0.0..=1.0).contains(n))
                && g.width.is_finite()
                && g.width > 0.0
                && g.segments.iter().flatten().flatten().all(|n| n.is_finite())
        };
        if !self.wires.iter().all(ok) {
            return Err("placement wires need finite points, a positive width and colours in 0..=1".into());
        }
        let vertices: usize = self.strips.iter().map(|s| s.vertices.len()).sum();
        if self.strips.len() > PLACEMENT_STRIPS_MAX || vertices > PLACEMENT_STRIP_VERTICES_MAX {
            return Err(format!(
                "placement strips are limited to {PLACEMENT_STRIPS_MAX} strips and {PLACEMENT_STRIP_VERTICES_MAX} vertices"
            ));
        }
        let ok = |s: &PlacementStrip| {
            s.color.iter().chain([&s.alpha]).all(|n| (0.0..=1.0).contains(n))
                && s.vertices.len() >= 3
                && s.vertices.iter().flatten().all(|n| n.is_finite())
        };
        if !self.strips.iter().all(ok) {
            return Err("placement strips need three finite vertices or more and colours in 0..=1".into());
        }
        Ok(())
    }
}

/// The largest world length of a gizmo axis.
pub const GIZMO_SIZE_MAX: f32 = 1000.0;

/// Which of the gizmo's tools is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GizmoTool {
    /// Axis arrows, plane squares and the free-move ring.
    Translate,
    /// One ring about each axis and the view ring.
    Rotate,
    /// Axis stalks ending in cubes, and the uniform-scale cube.
    Scale,
}

/// One handle of the gizmo, for its hot (hovered) and active (dragged) state.
/// `x`, `y` and `z` are the axis arrow, ring or stalk by the tool; `xy`, `yz`
/// and `zx` the plane square across two axes; `screen` the free-move ring
/// (translate), the view ring (rotate) or the uniform cube (scale).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GizmoHandle {
    X,
    Y,
    Z,
    Xy,
    Yz,
    Zx,
    Screen,
}

/// A gizmo at `origin` on three orthonormal `axes` (the gizmo's x, y and z:
/// the world's, or the selection's own in local mode), each `size` world
/// units long. The editor keeps the hit-testing: it sends which handle the
/// pointer is over (`hot`) and which one a drag holds (`active`), and the game
/// draws them lit, over the level (the gizmo is not depth-tested).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkGizmo {
    pub origin: [f32; 3],
    pub axes: [[f32; 3]; 3],
    pub tool: GizmoTool,
    pub size: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hot: Option<GizmoHandle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<GizmoHandle>,
    /// The handles drawn, for an operation that has fewer than the tool's
    /// (a facing-only placement turns about z alone): absent draws them all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handles: Option<Vec<GizmoHandle>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkBox {
    pub origin: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub size: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkStyle {
    Selected,
    Candidate,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarksParams {
    pub marks: Vec<Mark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ttl_ms: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefusedMark {
    pub index: usize,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarksResult {
    /// The number of accepted marks in the replacement set.
    pub held: usize,
    pub drawn: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    pub refused: Vec<RefusedMark>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    fn round_trip<T: DeserializeOwned + Serialize>(wire: Value) {
        let typed: T = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(serde_json::to_value(typed).unwrap(), wire);
    }

    #[test]
    fn link_wire_round_trips() {
        round_trip::<LinkParams>(json!({"editor": "test-editor", "mode": "view"}));
        round_trip::<LinkParams>(
            json!({"editor": "test-editor", "mode": "edit", "text": "Aim select", "ttl_ms": 500}),
        );
        round_trip::<LinkParams>(json!({"editor": "test-editor", "mode": "blocked"}));
        round_trip::<LinkParams>(json!({"clear": true}));
        round_trip::<LinkResult>(json!({"shown": true, "expires_ms": 500}));
        round_trip::<LinkResult>(
            json!({"shown": false, "why": "this host has no window", "expires_ms": 0}),
        );
    }

    #[test]
    fn focus_wire_round_trips() {
        round_trip::<FocusResult>(json!({"focused": true}));
        round_trip::<FocusResult>(json!({"focused": false, "why": "this host has no window"}));
    }

    #[test]
    fn a_gizmo_mark_round_trips_with_its_hot_and_active_handles() {
        round_trip::<MarksParams>(json!({
            "marks": [{
                "gizmo": {
                    "origin": [1.0, 2.0, 3.0],
                    "axes": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                    "tool": "rotate", "size": 2.5, "hot": "xy", "active": "screen",
                    "handles": ["z", "screen"]
                },
                "color": [1.0, 1.0, 1.0]
            }]
        }));
        // The handle states are optional and left out when absent.
        round_trip::<MarksParams>(json!({
            "marks": [{
                "gizmo": {
                    "origin": [0.0, 0.0, 0.0],
                    "axes": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                    "tool": "translate", "size": 1.0
                },
                "color": [1.0, 1.0, 1.0]
            }]
        }));
    }

    #[test]
    fn a_mark_takes_exactly_one_geometry_and_a_gizmo_is_one() {
        let gizmo = json!({
            "origin": [0.0, 0.0, 0.0],
            "axes": [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            "tool": "scale", "size": 1.0
        });
        let both = json!({"gizmo": gizmo, "point": [0, 0, 0], "color": [1, 1, 1]});
        assert!(serde_json::from_value::<Mark>(both).is_err());
        assert!(serde_json::from_value::<Mark>(json!({"gizmo": null, "color": [1, 1, 1]})).is_err());
        let bad_tool = json!({"gizmo": {"tool": "move"}, "color": [1, 1, 1]});
        assert!(serde_json::from_value::<Mark>(bad_tool).is_err());
        let mark: Mark = serde_json::from_value(json!({"gizmo": gizmo, "color": [1, 1, 1]})).unwrap();
        assert!(matches!(mark.geometry, MarkGeometry::Gizmo(MarkGizmo { tool: GizmoTool::Scale, .. })));
    }

    #[test]
    fn marks_wire_round_trips() {
        round_trip::<MarksParams>(json!({
            "marks": [
                {"object": "12345678", "color": [1.0, 0.0, 0.5], "style": "selected"},
                {
                    "box": {
                        "origin": [0.0, 1.0, 2.0], "forward": [1.0, 0.0, 0.0],
                        "up": [0.0, 0.0, 1.0], "size": [0.5, 1.0, 2.0]
                    },
                    "color": [0.25, 0.5, 0.75], "label": "sample", "xray": true
                },
                {"point": [2.0, 3.0, 4.0], "color": [0.0, 1.0, 0.0], "style": "candidate"}
            ],
            "ttl_ms": 800
        }));
        round_trip::<MarksResult>(json!({
            "held": 2, "drawn": true, "refused": [{"index": 0, "why": "object is gone"}]
        }));
        round_trip::<MarksResult>(
            json!({"held": 0, "drawn": false, "why": "no window", "refused": []}),
        );
    }

    #[test]
    fn a_placements_mark_round_trips_with_and_without_its_geometry() {
        // The revision alone: keep what the game holds for it.
        round_trip::<MarksParams>(json!({"marks": [{"placements": {"rev": 7}, "color": [1.0, 1.0, 1.0]}]}));
        round_trip::<MarksParams>(json!({
            "marks": [{
                "placements": {
                    "rev": 8,
                    "geometry": {
                        "fills": [[0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.5]],
                        "wires": [{"color": [1.0, 0.0, 0.0], "alpha": 1.0, "width": 2.0,
                                   "segments": [[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0]]]}],
                        "glyphs": []
                    }
                },
                "color": [1.0, 1.0, 1.0]
            }]
        }));
        let two = json!({"placements": {"rev": 1}, "point": [0, 0, 0], "color": [1, 1, 1]});
        assert!(serde_json::from_value::<Mark>(two).is_err());
        let unknown = json!({"placements": {"rev": 1, "camera": 3}, "color": [1, 1, 1]});
        assert!(serde_json::from_value::<Mark>(unknown).is_err());
    }

    #[test]
    fn placement_geometry_is_checked_for_triangles_finite_numbers_and_colours() {
        let vertex = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.5, 0.0, 1.0];
        let tri = |v: PlacementVertex| PlacementGeometry { glyphs: vec![v; 3], ..Default::default() };
        assert!(tri(vertex).check().is_ok());
        let two = PlacementGeometry { fills: vec![vertex; 2], ..Default::default() };
        assert!(two.check().unwrap_err().contains("whole triangles"));
        let mut nan = vertex;
        nan[0] = f32::NAN;
        assert!(tri(nan).check().is_err());
        let mut bright = vertex;
        bright[6] = 2.0;
        assert!(tri(bright).check().is_err());
        let wire = |width: f32| PlacementGeometry {
            wires: vec![PlacementWires { color: [1.0; 3], alpha: 1.0, width, segments: vec![[[0.0; 3], [1.0; 3]]] }],
            ..Default::default()
        };
        assert!(wire(2.0).check().is_ok());
        assert!(wire(0.0).check().is_err());
        assert!(PlacementGeometry::default().is_empty());
        assert!(!wire(2.0).is_empty());
    }

    /// An area's strip travels in its own field, which a set without one
    /// leaves out.
    #[test]
    fn a_placement_strip_round_trips_and_is_checked() {
        let geometry = |strips: serde_json::Value| {
            json!({"marks": [{
                "placements": {"rev": 1, "geometry": {"fills": [], "wires": [], "glyphs": [], "strips": strips}},
                "color": [1.0, 1.0, 1.0]
            }]})
        };
        let vertices = [[0.0, 0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 0.5, 0.0, 0.0], [1.0, 0.0, 0.0, -2.0, 1.0]];
        round_trip::<MarksParams>(geometry(json!([{"color": [0.5, 0.5, 0.5], "alpha": 1.0, "vertices": vertices}])));
        let bare = serde_json::to_value(PlacementGeometry::default()).unwrap();
        assert!(bare.get("strips").is_none(), "{bare}");

        let strip = |alpha: f32, vertices: Vec<[f32; 5]>| PlacementGeometry {
            strips: vec![PlacementStrip { color: [0.5; 3], alpha, vertices }],
            ..Default::default()
        };
        let good = strip(1.0, vertices.map(|v| v.map(|n: f64| n as f32)).to_vec());
        assert!(good.check().is_ok(), "a scrolled coordinate may leave 0..=1");
        assert!(!good.is_empty());
        assert!(strip(1.5, vec![[0.0; 5]; 3]).check().is_err());
        assert!(strip(1.0, vec![[0.0; 5]; 2]).check().is_err());
        assert!(strip(1.0, vec![[f32::NAN; 5]; 3]).check().is_err());
        let many = PLACEMENT_STRIP_VERTICES_MAX + 1;
        assert!(strip(1.0, vec![[0.0; 5]; many]).check().unwrap_err().contains("limited"));
    }
}
