//! **Steer in 3D** (docs/apps/studio/design/tags.md, "Steer in 3D"): which
//! fields place something over a model, where it stands there, and what is
//! written when it is kept. The dialog is `ui::screens::tag::steer`.
//!
//! ```text
//! marker_groups[i].markers[j].translation   the marker, on its bone
//! camera_marker_name, seats[..]..           the marker of that name
//! control_points[i].position                a camera's track, from the
//!                                           camera marker of what uses it
//! ```
//!
//! A place is stored against a frame of its own ([`Place::frame`]) and is
//! shown in the model's space ([`Held::stand`]).

use anim_edit::turn::{hamilton, rotate, unit};
use map::{FourCC, TagId};
use scenario_edit::native_view::preview::Matrix;

use super::index_links::place;
use super::tag_doc::{TagDoc, TagWrite};
use super::{App, tag_api};

type V3 = [f32; 3];
type Turn = [f32; 4];

/// How a field says where something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Way {
    /// It is the place, of a marker of the render model.
    Marker,
    /// It names a marker of the unit's model.
    Named,
    /// It is a point of a camera's track.
    Track,
}

/// The markers a unit names.
const NAMES: [&str; 6] = [
    "camera_marker_name",
    "camera_submerged_marker_name",
    "seats.camera_marker_name",
    "seats.camera_submerged_marker_name",
    "seats.seat_marker_name",
    "seats.entry_marker_name",
];

fn way(group: FourCC, path: &str) -> Option<Way> {
    match &group.0 {
        b"mode" if place(path) == "marker_groups.markers.translation" => Some(Way::Marker),
        b"trak" if place(path) == "control_points.position" => Some(Way::Track),
        b"vehi" | b"bipd" if NAMES.contains(&place(path).as_str()) => Some(Way::Named),
        _ => None,
    }
}

/// Whether the field at `path` of a tag of `group` has **Steer in 3D**.
pub(crate) fn steers(group: FourCC, path: &str) -> bool {
    way(group, path).is_some()
}

/// What a place is stored against.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Against {
    /// A bone of the model, turning with it.
    Bone(usize),
    /// A point on a bone, level with the model whatever way the bone turns.
    Point(usize, V3),
}

/// Something with a place and a turn over a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// It is a camera's: it can be looked through as the game does.
    pub camera: bool,
    /// The tag it is in, and where its place and its turn are there.
    pub tag: TagId,
    at: u32,
    turn: u32,
    /// The tag whose model it is shown over.
    pub of: TagId,
    from: Against,
    /// Why it cannot be kept.
    pub off: Option<String>,
    /// It is in another tag than the field it was asked from.
    elsewhere: bool,
}

impl Place {
    /// Which ways it is turned: leaned, tilted and turned round. A point of
    /// a camera's track is only tilted: the game finds it by how far up the
    /// player looks (docs/apps/studio/camera-tracks.md, "The tag").
    pub fn turns(&self) -> [bool; 3] {
        let round = matches!(self.from, Against::Bone(_));
        [round, true, round]
    }

    /// What it is stored against, in the space of a model whose bones stand
    /// at `bones`.
    pub fn frame(&self, bones: &[Matrix]) -> Matrix {
        let bone = |n: usize| bones.get(n).copied().unwrap_or(Matrix::IDENTITY);
        match self.from {
            Against::Bone(n) => bone(n),
            Against::Point(n, at) => Matrix { position: bone(n).point(at), ..Matrix::IDENTITY },
        }
    }
}

fn dot(a: V3, b: V3) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// Where a place is while it is steered, as its tag stores it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub at: V3,
    pub turn: Turn,
}

impl Held {
    /// It, in the model's space.
    pub fn stand(&self, frame: &Matrix) -> Matrix {
        let turn = unit(self.turn);
        let [forward, left, up] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| rotate(turn, v));
        frame.compose(&Matrix { scale: 1.0, forward, left, up, position: self.at })
    }

    /// Moved by `by` in the model's space.
    pub fn moved(&mut self, frame: &Matrix, by: V3) {
        let by = local(frame, by);
        let scale = if frame.scale.abs() > 1e-6 { frame.scale } else { 1.0 };
        self.at = std::array::from_fn(|i| self.at[i] + by[i] / scale);
    }

    /// Turned by `angle` round `axis` of the model's space, where it is.
    pub fn turned(&mut self, frame: &Matrix, axis: V3, angle: f32) {
        let (sin, cos) = (angle * 0.5).sin_cos();
        let [x, y, z] = local(frame, axis);
        self.turn = unit(hamilton([x * sin, y * sin, z * sin, cos], unit(self.turn)));
    }
}

/// A direction of the model's space, in `frame`'s.
fn local(frame: &Matrix, v: V3) -> V3 {
    [frame.forward, frame.left, frame.up].map(|axis| dot(v, axis))
}

/// Which way it faces round, up from level and leaned, in degrees.
pub fn angles(stand: &Matrix) -> [f32; 3] {
    let ([fx, fy, fz], left, up) = (stand.forward, stand.left, stand.up);
    [fy.atan2(fx), fz.clamp(-1.0, 1.0).asin(), left[2].atan2(up[2])].map(f32::to_degrees)
}

fn address(doc: &TagDoc, tag: TagId, path: &str) -> Result<u32, String> {
    let (at, _, field) = tag_api::resolve(doc, tag, path)?;
    Ok(at + field.offset)
}

fn floats<const N: usize>(doc: &TagDoc, tag: TagId, at: u32) -> Result<[f32; N], String> {
    let bytes = doc.read(tag, at, 4 * N as u32).filter(|b| b.len() == 4 * N).ok_or("its place cannot be read")?;
    Ok(std::array::from_fn(|i| f32::from_le_bytes([0, 1, 2, 3].map(|k| bytes[4 * i + k]))))
}

/// The string at `path`; none where it names nothing.
fn name_at(doc: &TagDoc, tag: TagId, path: &str) -> Option<String> {
    let at = address(doc, tag, path).ok()?;
    let id = u32::from_le_bytes(doc.read(tag, at, 4)?.try_into().ok()?);
    doc.string(id).filter(|name| !name.is_empty()).map(str::to_owned)
}

/// The entry the field at `path` is in, with its dot: `seats[2].` of
/// `seats[2].camera_marker_name`, nothing of the tag's own.
fn entry(path: &str) -> &str {
    path.rfind('.').map_or("", |dot| &path[..=dot])
}

/// The unit's own part of a path of its camera's tracks: `seats[2].` of
/// `seats[2].camera_tracks[0].track`.
fn whose(path: &str) -> Option<&str> {
    path.rfind("camera_tracks[").map(|at| &path[..at])
}

impl App {
    /// What the field at `path` of `tag` places, and over which model.
    pub fn steer_place(&mut self, tag: TagId, path: &str) -> Result<Place, String> {
        let group = self.shown_tags().tag(tag).ok_or("no such tag")?.group;
        match way(group, path).ok_or_else(|| format!("{path} has no place in 3D"))? {
            Way::Marker => self.steer_marker(tag, tag, entry(path).trim_end_matches('.'), false),
            Way::Named => {
                let name = name_at(self.shown_tags(), tag, path).ok_or("It names no marker")?;
                let (mode, at) = self.marker_of(tag, &name)?;
                self.steer_marker(mode, tag, &at, path.contains("camera"))
            }
            Way::Track => self.steer_track(tag, entry(path)),
        }
    }

    /// The render model of `unit`, and the path there of its marker `name`:
    /// the one for any look, else its first.
    fn marker_of(&mut self, unit: TagId, name: &str) -> Result<(TagId, String), String> {
        self.model_view.state_for(unit);
        let mode = self.model_setup(unit)?.target.mode;
        let all = self.model_markers(mode)?;
        let named = || all.iter().filter(|m| m.name == name);
        let m = named().find(|m| m.region == -1).or_else(|| named().next()).ok_or_else(|| format!("Its model has no marker {name}"))?;
        Ok((mode, format!("marker_groups[{}].markers[{}]", m.group, m.index)))
    }

    /// The marker at `path` of the render model `mode`, shown over `of`.
    fn steer_marker(&self, mode: TagId, of: TagId, path: &str, camera: bool) -> Result<Place, String> {
        let doc = self.shown_tags();
        let at = address(doc, mode, &format!("{path}.translation"))?;
        let turn = address(doc, mode, &format!("{path}.rotation"))?;
        let bone = address(doc, mode, &format!("{path}.node"))?;
        let bone = doc.read(mode, bone, 1).and_then(|b| b.first().copied()).ok_or("its bone cannot be read")?;
        let group = path.split('.').next().unwrap_or(path);
        let name = name_at(doc, mode, &format!("{group}.name")).unwrap_or_else(|| "the marker".to_owned());
        Ok(Place {
            camera: camera || name.contains("camera"),
            name,
            tag: mode,
            at,
            turn,
            of,
            from: Against::Bone(bone.into()),
            off: refusal(doc, mode, at, turn, mode != of),
            elsewhere: mode != of,
        })
    }

    /// The point `entry` (`control_points[3].`) of the track `tag`: it is
    /// from the camera marker of the first vehicle or character that uses
    /// the track, level with it.
    fn steer_track(&mut self, tag: TagId, entry: &str) -> Result<Place, String> {
        let doc = self.shown_tags();
        let at = address(doc, tag, &format!("{entry}position"))?;
        let turn = address(doc, tag, &format!("{entry}orientation"))?;
        let units = doc.tags().iter().filter(|t| matches!(&t.group.0, b"vehi" | b"bipd"));
        let uses = units.flat_map(|unit| {
            let links = doc.tag_refs(unit.id, None).links;
            links.into_iter().filter(move |l| l.tag == tag).filter_map(move |l| Some((unit.id, whose(&l.via)?.to_owned())))
        });
        let named: Vec<(TagId, String)> = uses
            .filter_map(|(unit, seat)| {
                let own = name_at(doc, unit, &format!("{seat}camera_marker_name"));
                Some((unit, own.or_else(|| name_at(doc, unit, "camera_marker_name"))?))
            })
            .collect();
        let off = refusal(doc, tag, at, turn, false);
        let point = entry.trim_end_matches("].").rsplit('[').next().unwrap_or("0");
        let name = format!("point {point} of the camera's track");
        let mut why = "No vehicle or character of this level uses this track".to_owned();
        for (unit, marker) in named {
            let found = self.marker_of(unit, &marker).and_then(|(mode, path)| self.steer_marker(mode, unit, &path, true));
            match found {
                Ok(m) => {
                    let Against::Bone(bone) = m.from else { continue };
                    let from = Against::Point(bone, floats(self.shown_tags(), m.tag, m.at)?);
                    return Ok(Place { name, camera: true, tag, at, turn, of: unit, from, off, elsewhere: false });
                }
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// Where `place` is, as its tag has it.
    pub fn steer_read(&self, place: &Place) -> Result<Held, String> {
        let doc = self.shown_tags();
        Ok(Held { at: floats(doc, place.tag, place.at)?, turn: floats(doc, place.tag, place.turn)? })
    }

    /// Keep `held` as where `place` is: one undo step, of what changed.
    pub fn steer_keep(&mut self, place: &Place, held: &Held) -> Result<(), String> {
        let was = self.steer_read(place)?;
        let bytes = |v: &[f32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let parts = [(place.at, held.at != was.at, bytes(&held.at)), (place.turn, held.turn != was.turn, bytes(&held.turn))];
        if parts.iter().all(|(_, changed, _)| !changed) {
            return Ok(());
        }
        if !held.at.iter().chain(&held.turn).all(|v| v.is_finite()) {
            return Err("Its place is not a number".to_owned());
        }
        let label = format!("Steer {}", place.name);
        self.tag_step(label.clone(), |app| {
            for (address, _, bytes) in parts.into_iter().filter(|(_, changed, _)| *changed) {
                let write = TagWrite { tag: place.tag, address, bytes, label: label.clone(), merge: None };
                let doc = app.shown_tags_mut();
                if place.elsewhere { doc.write_all(write)? } else { doc.write(write)? }
            }
            Ok(())
        })
    }
}

/// Why the place at `at` and the turn at `turn` of `tag` cannot be written.
fn refusal(doc: &TagDoc, tag: TagId, at: u32, turn: u32, shared: bool) -> Option<String> {
    doc.write_refusal(tag, at, 12, shared).or_else(|| doc.write_refusal(tag, turn, 16, shared))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use crate::api::anim::tests::anim_map_parts;
    use crate::app::tag_tests;

    fn close(a: V3, b: V3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn the_fields_that_place_something_are_steered() {
        let steers = |group: &[u8; 4], path| steers(FourCC(*group), path);
        assert!(steers(b"mode", "marker_groups[3].markers[0].translation"));
        assert!(steers(b"vehi", "seats[2].camera_marker_name") && steers(b"bipd", "camera_marker_name"));
        assert!(steers(b"trak", "control_points[4].position"));
        assert!(!steers(b"mode", "nodes[1].default_translation") && !steers(b"vehi", "seats[2].label"));
        assert_eq!(whose("seats[2].camera_tracks[0].track"), Some("seats[2]."));
        assert_eq!((whose("camera_tracks[1].track"), whose("model")), (Some(""), None));
        assert_eq!((entry("seats[2].label"), entry("label")), ("seats[2].", ""));
    }

    #[test]
    fn a_place_moves_and_turns_the_way_it_is_seen() {
        // A bone a quarter turned to its left, ten along, twice the size.
        let bone = Matrix { scale: 2.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [10.0, 0.0, 0.0] };
        let mut held = Held { at: [1.0, 0.0, 0.0], turn: [0.0, 0.0, 0.0, 1.0] };
        assert!(close(held.stand(&bone).position, [10.0, 2.0, 0.0]));
        held.moved(&bone, [3.0, 0.0, 1.0]);
        let stand = held.stand(&bone);
        assert!(close(stand.position, [13.0, 2.0, 1.0]), "{stand:?}");
        assert!(close(stand.forward, [0.0, 1.0, 0.0]));

        // Round the model's up, then nose down round its own left.
        held.turned(&bone, [0.0, 0.0, 1.0], -FRAC_PI_2);
        let stand = held.stand(&bone);
        assert!(close(stand.forward, [1.0, 0.0, 0.0]) && close(stand.position, [13.0, 2.0, 1.0]), "{stand:?}");
        held.turned(&bone, stand.left, 0.5);
        let [turn, tilt, lean] = angles(&held.stand(&bone));
        assert!(turn.abs() < 1e-3 && (tilt + 0.5f32.to_degrees()).abs() < 1e-3 && lean.abs() < 1e-3, "{turn} {tilt} {lean}");
    }

    #[test]
    fn a_marker_is_kept_in_one_step_and_undone_in_one() {
        let dir = std::env::temp_dir().join(format!("h2studio-steer-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = anim_map_parts(true, true, &["gun"], &|_, _| ());
        let (mut app, ..) = tag_tests::app_with_registry(&dir, map, tags::registry::Registry::builtin());
        let mode = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"mode").unwrap().id;
        let place = app.steer_place(mode, "marker_groups[0].markers[0].translation").unwrap();
        assert_eq!((place.name.as_str(), place.tag, place.of, place.off.clone()), ("turret", mode, mode, None));
        assert_eq!(place.turns(), [true; 3]);
        assert_eq!(Place { from: Against::Point(0, [0.0; 3]), ..place.clone() }.turns(), [false, true, false]);
        let was = app.steer_read(&place).unwrap();
        assert_eq!(was.at, [0.0, 0.0, 1.0]);

        let steps = app.shown_tags().undo_len();
        app.steer_keep(&place, &was).unwrap();
        assert_eq!(app.shown_tags().undo_len(), steps, "nothing moved, nothing to undo");
        let mut held = was;
        held.moved(&Matrix::IDENTITY, [0.5, 0.0, 0.0]);
        held.turned(&Matrix::IDENTITY, [0.0, 0.0, 1.0], FRAC_PI_2);
        app.steer_keep(&place, &held).unwrap();
        assert_eq!(app.steer_read(&place).unwrap(), held);
        assert_eq!(app.shown_tags().undo_len(), steps + 1);
        app.shown_tags_mut().undo();
        assert_eq!(app.steer_read(&place).unwrap(), was);

        // The same marker, by its name from the unit that has the model.
        let unit = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"bipd").unwrap().id;
        let (of, path) = app.marker_of(unit, "turret").unwrap();
        assert_eq!((of, path.as_str()), (mode, "marker_groups[0].markers[0]"));
        assert_eq!(app.marker_of(unit, "nose").unwrap_err(), "Its model has no marker nose");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
