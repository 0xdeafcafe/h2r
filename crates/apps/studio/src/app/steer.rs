//! **Steer in 3D** (docs/apps/studio/design/tags.md, "Steer in 3D"): which
//! fields place something over a model, where it stands there, and what is
//! written when it is kept. The dialog is `ui::screens::tag::steer`.
//!
//! ```text
//! marker_groups[i].markers[j].translation   the marker, on its bone
//! camera_marker_name, seats[..]..           the marker of that name
//! control_points[i].position                a camera's track, from the
//!                                           camera marker of what uses it
//! nodes[i].translation                      the bone at rest, on the one
//!                                           it hangs from
//! ragdoll_constraints[i]..position          a joint of the physics, on
//!                                           either of its bodies ([`joint`])
//! ```
//!
//! Numbers that are a shape over the model, a seat's look limits among them,
//! are changed in the Preview's Shape view and not in the dialog (`shape`).
//!
//! A place is stored against a frame of its own ([`Place::frame`]) and is
//! shown in the model's space ([`Held::stand`]).

use anim_edit::turn::{hamilton, rotate, unit};
use map::{FourCC, TagId};
use scenario_edit::native_view::preview::Matrix;

use super::index_links::place;
use super::rig::bones::BoneEdit;
use super::tag_doc::{TagDoc, TagWrite};
use super::{App, tag_api};

mod joint;
mod shape;

pub(crate) use shape::{Drawn, Entry, Shapes, entry_of, has_shapes};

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
    /// It is where a bone rests.
    Bone,
    /// It is where a joint of the physics holds one of its bodies.
    Joint,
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
        b"mode" | b"hlmt" if place(path) == "nodes.translation" => Some(Way::Bone),
        b"phmo" if joint::holds(path) => Some(Way::Joint),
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
    /// The model itself.
    Model,
    /// A bone of the model, turning with it.
    Bone(usize),
    /// A point on a bone, level with the model whatever way the bone turns.
    Point(usize, V3),
}

/// Where a turn is in its tag, and how it is written there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Turned {
    Quaternion(u32),
    /// Its forward, left and up, one after the other.
    Axes(u32),
}

impl Turned {
    fn read(self, doc: &TagDoc, tag: TagId) -> Result<Turn, String> {
        match self {
            Self::Quaternion(at) => floats(doc, tag, at),
            Self::Axes(at) => joint::turn_of(doc, tag, at),
        }
    }

    fn write(self, turn: Turn) -> (u32, Vec<f32>) {
        match self {
            Self::Quaternion(at) => (at, turn.to_vec()),
            Self::Axes(at) => (at, joint::axes_of(turn).to_vec()),
        }
    }

    /// Where it is, and how many bytes long.
    fn span(self) -> (u32, u32) {
        match self {
            Self::Quaternion(at) => (at, 16),
            Self::Axes(at) => (at, 36),
        }
    }
}

/// What else is written with a place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Keeps {
    /// Nothing. `elsewhere`: it is in another tag than the field it was
    /// asked from.
    Alone { elsewhere: bool },
    /// Every list that has the bone, and the way back from it and from what
    /// hangs from it ([`App::edit_bones`]).
    Bone(usize),
    /// The joint's place on its other body.
    Joint(joint::Other),
}

/// Something with a place and a turn over a model.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub name: String,
    /// It is a camera's: it can be looked through as the game does.
    pub camera: bool,
    /// What it is: `marker`.
    pub noun: &'static str,
    /// The tag it is in, and where its place and its turn are there.
    pub tag: TagId,
    at: u32,
    turn: Turned,
    /// The tag whose model it is shown over.
    pub of: TagId,
    from: Against,
    keeps: Keeps,
    /// Why it cannot be kept.
    pub off: Option<String>,
}

impl Place {
    /// Which ways it is turned: leaned, tilted and turned round. A point of
    /// a camera's track is only tilted: the game finds it by how far up the
    /// player looks (docs/apps/studio/camera-tracks.md, "The tag").
    pub fn turns(&self) -> [bool; 3] {
        let round = !matches!(self.from, Against::Point(..));
        [round, true, round]
    }

    /// What it is stored against, in the space of a model whose bones stand
    /// at `bones`.
    pub fn frame(&self, bones: &[Matrix]) -> Matrix {
        let bone = |n: usize| bones.get(n).copied().unwrap_or(Matrix::IDENTITY);
        match self.from {
            Against::Model => Matrix::IDENTITY,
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

#[cfg_attr(test, heard_macro::heard)]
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
            Way::Bone => self.steer_bone(tag, path),
            Way::Joint => self.steer_joint(tag, path),
        }
    }

    /// The bone whose place is at `path` (`nodes[3].translation`) of the
    /// model or the render model `of`.
    fn steer_bone(&mut self, of: TagId, path: &str) -> Result<Place, String> {
        let number = path.split(['[', ']']).nth(1).and_then(|n| n.parse::<usize>().ok());
        let number = number.ok_or("It is no bone")?;
        let mode = if self.shown_tags().tag(of).is_some_and(|t| t.group.0 == *b"mode") {
            of
        } else {
            self.model_view.state_for(of);
            self.model_setup(of)?.target.mode
        };
        let bones = self.rest_bones(mode)?;
        let bone = bones.get(number).ok_or("The model it is drawn with has no such bone")?;
        let doc = self.shown_tags();
        let entry = format!("nodes[{number}].");
        Ok(Place {
            name: bone.name.clone().unwrap_or_else(|| format!("bone {number}")),
            camera: false,
            noun: "bone",
            tag: mode,
            at: address(doc, mode, &format!("{entry}translation"))?,
            turn: Turned::Quaternion(address(doc, mode, &format!("{entry}orientation"))?),
            of,
            from: usize::try_from(bone.parent).map_or(Against::Model, Against::Bone),
            keeps: Keeps::Bone(number),
            off: self.bones_fixed(mode),
        })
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
        let turn = Turned::Quaternion(address(doc, mode, &format!("{path}.rotation"))?);
        let bone = address(doc, mode, &format!("{path}.node"))?;
        let bone = doc.read(mode, bone, 1).and_then(|b| b.first().copied()).ok_or("its bone cannot be read")?;
        let group = path.split('.').next().unwrap_or(path);
        let name = name_at(doc, mode, &format!("{group}.name")).unwrap_or_else(|| "the marker".to_owned());
        let camera = camera || name.contains("camera");
        Ok(Place {
            camera,
            noun: if camera { "camera" } else { "marker" },
            name,
            tag: mode,
            at,
            turn,
            of,
            from: Against::Bone(bone.into()),
            keeps: Keeps::Alone { elsewhere: mode != of },
            off: refusal(doc, mode, at, turn, mode != of),
        })
    }

    /// The point `entry` (`control_points[3].`) of the track `tag`: it is
    /// from the camera marker of the first vehicle or character that uses
    /// the track, level with it.
    fn steer_track(&mut self, tag: TagId, entry: &str) -> Result<Place, String> {
        let doc = self.shown_tags();
        let at = address(doc, tag, &format!("{entry}position"))?;
        let turn = Turned::Quaternion(address(doc, tag, &format!("{entry}orientation"))?);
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
                    return Ok(Place { name, camera: true, noun: "camera", tag, at, turn, of: unit, from, keeps: Keeps::Alone { elsewhere: false }, off });
                }
                Err(e) => why = e,
            }
        }
        Err(why)
    }

    /// Where `place` is, as its tag has it.
    pub fn steer_read(&self, place: &Place) -> Result<Held, String> {
        let doc = self.shown_tags();
        Ok(Held { at: floats(doc, place.tag, place.at)?, turn: place.turn.read(doc, place.tag)? })
    }

    /// Keep `held` as where `place` is: one undo step, of what changed.
    pub fn steer_keep(&mut self, place: &Place, held: &Held) -> Result<(), String> {
        let was = self.steer_read(place)?;
        let (at, turn) = ((held.at != was.at).then_some(held.at), (held.turn != was.turn).then_some(held.turn));
        if at.is_none() && turn.is_none() {
            return Ok(());
        }
        if !held.at.iter().chain(&held.turn).all(|v| v.is_finite()) {
            return Err("Its place is not a number".to_owned());
        }
        if let Keeps::Bone(n) = place.keeps {
            let bone = anim_edit::Bone::Number(n);
            return self.edit_bones(place.tag, &[BoneEdit::Move { bone, at, turn }], None).map(|_| ());
        }
        let mut parts: Vec<(u32, Vec<f32>)> = at.map(|at| (place.at, at.to_vec())).into_iter().collect();
        parts.extend(turn.map(|turn| place.turn.write(turn)));
        if let Keeps::Joint(other) = &place.keeps {
            parts.extend(other.writes(self.shown_tags(), place.tag, &was, held)?);
        }
        let everywhere = place.keeps == Keeps::Alone { elsewhere: true };
        let label = format!("Steer {}", place.name);
        self.tag_step(label.clone(), |app| {
            for (address, values) in parts {
                let bytes = values.iter().flat_map(|v| v.to_le_bytes()).collect();
                let write = TagWrite { tag: place.tag, address, bytes, label: label.clone(), merge: None };
                let doc = app.shown_tags_mut();
                if everywhere { doc.write_all(write)? } else { doc.write(write)? }
            }
            Ok(())
        })
    }
}

/// Why the place at `at` and the turn at `turn` of `tag` cannot be written.
fn refusal(doc: &TagDoc, tag: TagId, at: u32, turn: Turned, shared: bool) -> Option<String> {
    let (turn, len) = turn.span();
    doc.write_refusal(tag, at, 12, shared).or_else(|| doc.write_refusal(tag, turn, len, shared))
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;
    use crate::api::anim::tests::{anim_map_jointed, anim_map_parts};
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
        assert!(steers(b"mode", "nodes[1].translation") && steers(b"hlmt", "nodes[1].translation"));
        assert!(steers(b"phmo", "limited_hinge_constraints[0].+0x30"));
        assert!(!steers(b"mode", "nodes[1].inverse_position") && !steers(b"vehi", "seats[2].label"));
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

    #[test]
    fn a_bone_is_kept_in_every_list_that_has_it() {
        let dir = std::env::temp_dir().join(format!("h2studio-steer-bone-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let map = anim_map_parts(true, true, &[], &|_, _| ());
        let (mut app, ..) = tag_tests::app_with_registry(&dir, map, tags::registry::Registry::builtin());
        let find = |app: &App, group: &[u8; 4]| app.shown_tags().tags().iter().find(|t| t.group.0 == *group).unwrap().id;
        let (mode, hlmt) = (find(&app, b"mode"), find(&app, b"hlmt"));
        let place = app.steer_place(hlmt, "nodes[1].translation").unwrap();
        assert_eq!((place.name.as_str(), place.noun, place.tag, place.of, place.off.clone()), ("arm", "bone", mode, hlmt, None));
        assert_eq!((place.from, place.turns()), (Against::Bone(0), [true; 3]));
        assert_eq!(app.steer_place(mode, "nodes[0].translation").unwrap().from, Against::Model);
        assert!(app.steer_place(mode, "nodes[7].translation").is_err());

        let was = app.steer_read(&place).unwrap();
        assert_eq!(was.at, [1.0, 0.0, 0.0]);
        let steps = app.shown_tags().undo_len();
        let mut held = was;
        held.moved(&Matrix::IDENTITY, [0.0, 0.5, 0.0]);
        app.steer_keep(&place, &held).unwrap();
        assert_eq!(app.shown_tags().undo_len(), steps + 1);
        for tag in [mode, hlmt] {
            let doc = app.shown_tags();
            let read = |field: &str| floats::<3>(doc, tag, address(doc, tag, &format!("nodes[1].{field}")).unwrap()).unwrap();
            assert_eq!((read("translation"), read("inverse_position")), ([1.0, 0.5, 0.0], [-1.0, -0.5, 0.0]));
        }
        app.shown_tags_mut().undo();
        assert_eq!(app.steer_read(&place).unwrap(), was);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_joint_is_kept_on_both_its_bodies() {
        let dir = std::env::temp_dir().join(format!("h2studio-steer-joint-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = tag_tests::app_with_registry(&dir, anim_map_jointed(), tags::registry::Registry::builtin());
        let phmo = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"phmo").unwrap().id;
        // As the form names them.
        let [first, second] = ["+0x30", "+0x64"].map(|at| app.steer_place(phmo, &format!("ragdoll_constraints[0].{at}")).unwrap());
        assert_eq!((first.name.as_str(), first.noun, first.off.clone()), ("the joint elbow", "joint", None));
        assert_eq!((first.from, second.from), (Against::Bone(0), Against::Bone(1)));
        let was = [&first, &second].map(|p| app.steer_read(p).unwrap());
        assert_eq!(was.map(|h| h.at), [[1.0, 0.0, 0.0], [0.0; 3]]);

        let steps = app.shown_tags().undo_len();
        let mut held = was[0];
        held.moved(&Matrix::IDENTITY, [0.0, 0.0, 0.25]);
        app.steer_keep(&first, &held).unwrap();
        assert_eq!(app.shown_tags().undo_len(), steps + 1);
        let now = [&first, &second].map(|p| app.steer_read(p).unwrap());
        assert!(close(now[0].at, [1.0, 0.0, 0.25]) && close(now[1].at, [0.0, 0.0, 0.25]), "{now:?}");
        assert_eq!(now.map(|h| h.turn), was.map(|h| h.turn), "it was not turned");
        app.shown_tags_mut().undo();
        assert_eq!([&first, &second].map(|p| app.steer_read(p).unwrap()), was);

        // Turned from the other side, both turn.
        let mut held = was[1];
        held.turned(&Matrix::IDENTITY, [0.0, 0.0, 1.0], 0.5);
        app.steer_keep(&second, &held).unwrap();
        let ahead = [&first, &second].map(|p| app.steer_read(p).unwrap().stand(&Matrix::IDENTITY).forward);
        assert!(close(ahead[0], ahead[1]) && ahead[0][1] > 0.4, "{ahead:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
