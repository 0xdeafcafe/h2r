//! Authored fields used by the gameplay markers and labels.
use super::Marker;
use crate::{BlockKind, Scenario, Value};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Gameplay {
    pub team: Option<i64>,
    pub flag_type: Option<i64>,
    pub identifier: Option<i64>,
    /// The rules that use a flag or bomb flag, its bits at `+0x16`:
    /// several flags or bombs (1), one (2), a neutral one (4). The game
    /// passes over a stand, spawn or goal without the bit of the rule being
    /// played (`0x00243b10`). `None` when not known.
    pub rules: Option<u16>,
    pub respawn: Option<i64>,
}

impl Gameplay {
    pub fn of(scenario: Option<&Scenario>, m: &Marker) -> Self {
        let Some(scenario) = scenario else {
            return Self::default();
        };
        let field = |name| {
            scenario
                .get(m.block, m.index, name)
                .ok()
                .and_then(Value::as_int)
        };
        match m.block {
            BlockKind::StartingLocations => Self {
                team: field("team"),
                ..Self::default()
            },
            BlockKind::NetgameFlags => Self {
                team: field("team"),
                flag_type: field("type"),
                identifier: field("identifier"),
                rules: scenario.block(m.block).entry(m.index).and_then(|e| {
                    Some(u16::from_le_bytes(e.get(0x16..0x18)?.try_into().ok()?))
                }),
                ..Self::default()
            },
            BlockKind::NetgameEquipment => Self {
                respawn: field("respawn time"),
                ..Self::default()
            },
            _ => Self::default(),
        }
    }

    /// The viewport caption: the kind alone ("Respawn", "Hill 3", "Bomb
    /// return"). What tunes it (respawn time, ID, team) is [`Self::detail`].
    pub fn label(&self) -> Option<String> {
        if self.respawn.is_some() {
            return Some("Respawn".to_owned());
        }
        if let Some(kind) = self.flag_type {
            return Some(match kind {
                11..=18 => format!("Hill {}", kind - 10),
                _ => flag_type_name(kind)
                    .map_or_else(|| format!("Flag type {kind}"), str::to_owned),
            });
        }
        self.odd_team().map(|team| format!("Team {team}"))
    }

    /// The caption's detail, for the hover and the Inspector only.
    pub fn detail(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(time) = self.respawn {
            parts.push(match time {
                0 => "collection default".to_owned(),
                t if t > 0 => format!("{t} s"),
                raw => format!("{raw}"),
            });
        }
        if self.flag_type.is_some()
            && let Some(id) = self.identifier
        {
            parts.push(format!("ID {id}"));
        }
        // Only with a kind to attach to: alone, the team is the caption.
        if self.respawn.is_some() || self.flag_type.is_some() {
            parts.extend(self.odd_team().map(|team| format!("Team {team}")));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// The hill a flag marks (1 to 8): one logical zone over all its points.
    pub fn hill(&self) -> Option<i64> {
        self.flag_type.filter(|k| (11..=18).contains(k)).map(|k| k - 10)
    }

    /// The palette covers the eight teams and neutral. A designator outside
    /// that range is kept as its authored number.
    fn odd_team(&self) -> Option<i64> {
        self.team.filter(|team| !(0..=8).contains(team))
    }
}

/// Objective types read by the engine (docs/live/bots/bots.md, section 3.7),
/// plus the teleporter pair identified in h1_convert::placements::H2Flag.
pub fn flag_type_name(kind: i64) -> Option<&'static str> {
    Some(match kind {
        0 => "CTF flag spawn",
        1 => "CTF flag return",
        2 => "Bomb spawn",
        3 => "Bomb return",
        4 => "Oddball spawn",
        6 => "Race checkpoint",
        7 => "Teleporter source",
        8 => "Teleporter destination",
        10 => "Territory marker",
        11..=18 => "Hill marker",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::{Ray, add, dot, marker_triangles_styled, pick, rotation, sub};
    use std::io::Cursor;

    fn marker(block: BlockKind, index: usize) -> Marker {
        Marker {
            block,
            index,
            position: [index as f32, 3.0, -4.0],
            axes: rotation([0.0; 3]),
            scale: 1.0,
            object: None,
        }
    }

    #[test]
    fn spawn_arrow_points_along_its_authored_facing() {
        let scenario = Scenario::read(
            &mut map::Map::from_reader(Cursor::new(crate::fixture::fixture())).unwrap(),
        )
        .unwrap();
        let m = crate::geometry::markers(&scenario)
            .into_iter()
            .find(|m| m.block == BlockKind::StartingLocations)
            .unwrap();
        // The fixture's starting location faces half a radian from +X.
        let facing = [0.5_f32.cos(), 0.5_f32.sin(), 0.0];
        let arrow_tip = marker_triangles_styled(&m, None)
            .into_iter()
            .flatten()
            .map(|p| sub(p, m.position))
            .max_by(|a, b| dot(*a, facing).total_cmp(&dot(*b, facing)))
            .unwrap();
        assert!(dot(arrow_tip, facing) > 0.9);
        assert!(dot(arrow_tip, [-facing[1], facing[0], 0.0]).abs() < 1e-5);
        assert!(arrow_tip[2].abs() < 0.1);
        assert_eq!(Gameplay::of(Some(&scenario), &m).team, Some(1));
    }

    #[test]
    fn picking_reaches_the_spawn_arrow_and_flag_pennant_tips() {
        let cases = [
            (BlockKind::StartingLocations, None, [0.95, 0.0, 0.04]),
            (BlockKind::NetgameFlags, Some(8), [0.75, 0.0, 1.60]),
        ];
        for (kind, flag_type, offset) in cases {
            let m = marker(kind, 0);
            let tip = add(m.position, offset);
            assert!(
                marker_triangles_styled(&m, flag_type)
                    .into_iter()
                    .flatten()
                    .any(|point| {
                        let delta = sub(point, tip);
                        dot(delta, delta) < 1e-8
                    })
            );
            let ray = Ray {
                origin: add(tip, [0.0, -5.0, 0.0]),
                dir: [0.0, 1.0, 0.0],
            };
            assert_eq!(pick(&[m], &ray), Some((kind, 0)));
        }
    }

    #[test]
    #[cfg(feature = "native-preview")]
    fn flag_type_changes_the_pennant_and_the_renderer_uses_its_team_tint() {
        let flag = marker(BlockKind::NetgameFlags, 2);
        let tint = [0.25, 0.75, 0.5];
        let render = |kind| {
            crate::render::glyph_vertices_styled(&[flag], &[], |_| false, |_| (tint, Some(kind)))
        };
        let source = render(7);
        assert!(source.iter().all(|v| v.color == tint));
        let tip_height = |vertices: &[crate::render::Vertex]| {
            vertices
                .iter()
                .filter(|v| v.position[0] > flag.position[0] + 0.7)
                .map(|v| v.position[2] - flag.position[2])
                .reduce(f32::max)
                .unwrap()
        };
        assert!(tip_height(&render(8)) > tip_height(&source) + 0.4);
        assert_ne!(
            marker_triangles_styled(&flag, Some(10)),
            marker_triangles_styled(&flag, Some(11))
        );
        assert_eq!(
            marker_triangles_styled(&flag, Some(99)),
            marker_triangles_styled(&flag, None)
        );
    }

    #[test]
    fn gameplay_labels_use_authored_fields_and_keep_unknown_values() {
        let scenario = Scenario::read(
            &mut map::Map::from_reader(Cursor::new(crate::fixture::fixture())).unwrap(),
        )
        .unwrap();
        let equip = marker(BlockKind::NetgameEquipment, 0);
        let data = Gameplay::of(Some(&scenario), &equip);
        assert_eq!(data.label().as_deref(), Some("Respawn"));
        assert_eq!(data.detail().as_deref(), Some("30 s"));
        let default_time = Gameplay {
            respawn: Some(0),
            ..data
        };
        assert_eq!(default_time.label().as_deref(), Some("Respawn"));
        assert_eq!(default_time.detail().as_deref(), Some("collection default"));
        let no_data = Gameplay::of(None, &equip);
        assert_eq!(no_data, Gameplay::default());
        assert!(no_data.label().is_none());

        let flag = Gameplay::of(Some(&scenario), &marker(BlockKind::NetgameFlags, 0));
        assert_eq!((flag.team, flag.flag_type), (Some(1), Some(2)));
        let unknown = Gameplay {
            flag_type: Some(41),
            identifier: Some(3),
            team: Some(30),
            ..flag
        };
        assert_eq!(unknown.label().as_deref(), Some("Flag type 41"));
        assert_eq!(unknown.detail().as_deref(), Some("ID 3 · Team 30"));
    }

    #[test]
    fn captions_are_short_and_the_detail_holds_the_rest() {
        let flag = |kind, id| Gameplay {
            flag_type: Some(kind),
            identifier: Some(id),
            ..Gameplay::default()
        };
        let hill = flag(13, 0);
        assert_eq!(hill.label().as_deref(), Some("Hill 3"));
        assert_eq!(hill.detail().as_deref(), Some("ID 0"));
        assert_eq!(hill.hill(), Some(3));
        assert_eq!(flag(3, 1).label().as_deref(), Some("Bomb return"));
        assert_eq!(flag(3, 1).hill(), None);
        for g in [hill, flag(3, 1), flag(99, 4), Gameplay { respawn: Some(0), ..Gameplay::default() }] {
            let text = g.label().unwrap();
            assert!(!text.contains(['·', '(', ')']) && !text.contains("ID"), "{text}");
        }
        // A team alone is the caption; with a kind it moves to the detail.
        let team = Gameplay { team: Some(9), ..Gameplay::default() };
        assert_eq!(team.label().as_deref(), Some("Team 9"));
        assert_eq!(team.detail(), None);
    }
}
