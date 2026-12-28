//! A joint of a physics model, for **Steer in 3D** ([`super`]): where it
//! holds its two bodies.
//!
//! A joint is kept twice, once from each body's node: a place and three
//! axes. The two meet while the model rests, so moving one moves the other
//! by as much there, and the bodies stay joined.

use anim_edit::turn::rotate;
use map::TagId;
use scenario_edit::native_view::invert;
use scenario_edit::native_view::preview::Matrix;

use super::{App, Against, Held, Keeps, Place, TagDoc, Turned, V3, address, floats, name_at, refusal};
use crate::app::anim::grab::matrix_rotation;
use crate::app::index_links::place;
use crate::app::rig::bones::RestBone;

/// The lists of joints. An entry of each starts the same: its name, the
/// nodes of its two bodies, then a scale, three axes and a place from each
/// (`constraint_header` in `crates/formats/tag-defs-data/defs/phmo.txt`).
const LISTS: [&str; 3] = ["ragdoll_constraints", "limited_hinge_constraints", "ball_and_socket_constraints"];
/// How the place from each body is named. The form names a field by where
/// it is when its entry has two of the name.
const PLACES: [[&str; 3]; 2] = [["+0x30", "header.frame_a.position", "a_position"], ["+0x64", "header.frame_b.position", "b_position"]];
/// Where in an entry the nodes and the places are, and how far before its
/// place a body has its axes.
const NODES: [u32; 2] = [4, 6];
const AT: [u32; 2] = [0x30, 0x64];
const AXES: u32 = 0x24;

/// One body's side of a joint, by the field its place is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Side<'a> {
    /// The joint, with its dot: `ragdoll_constraints[2].`.
    joint: &'a str,
    /// Which of its two bodies.
    body: usize,
}

impl<'a> Side<'a> {
    fn at(path: &'a str) -> Option<Self> {
        let place = place(path);
        let (list, field) = place.split_once('.')?;
        let body = PLACES.iter().position(|names| names.contains(&field)).filter(|_| LISTS.contains(&list))?;
        Some(Self { joint: &path[..=path.find('.')?], body })
    }

    fn other(self) -> Self {
        Self { body: 1 - self.body, ..self }
    }
}

/// Whether the field at `path` of a physics model is where a joint is.
pub(super) fn holds(path: &str) -> bool {
    Side::at(path).is_some()
}

/// The side of a joint that was not steered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Other {
    at: u32,
    axes: u32,
    /// The steered side's body, from this one's, at rest.
    by: Matrix,
}

/// Where three axes at `at` are turned.
pub(super) fn turn_of(doc: &TagDoc, tag: TagId, at: u32) -> Result<[f32; 4], String> {
    let axes = floats::<9>(doc, tag, at)?;
    let [x, y, z] = [0, 3, 6].map(|n| [axes[n], axes[n + 1], axes[n + 2]]);
    square([x, y, z]).then(|| matrix_rotation([x, y, z], 1.0)).ok_or_else(|| "Its three axes are not square to each other".to_owned())
}

/// Whether three axes are a turn: each one long, at right angles, and not
/// a mirror's.
fn square([x, y, z]: [V3; 3]) -> bool {
    let dot = super::dot;
    let near = |v: f32, to: f32| (v - to).abs() < 0.01;
    let cross = [x[1] * y[2] - x[2] * y[1], x[2] * y[0] - x[0] * y[2], x[0] * y[1] - x[1] * y[0]];
    [x, y, z].iter().all(|v| near(dot(*v, *v), 1.0)) && near(dot(x, y), 0.0) && near(dot(cross, z), 1.0)
}

/// The three axes of `turn`, in a row.
pub(super) fn axes_of(turn: [f32; 4]) -> [f32; 9] {
    let axes = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| rotate(turn, v));
    std::array::from_fn(|i| axes[i / 3][i % 3])
}

/// Where bone `n` stands in the model at rest.
pub(super) fn rests(bones: &[RestBone], n: Option<usize>) -> Matrix {
    let mut stand = Matrix::IDENTITY;
    let mut at = n;
    for _ in 0..bones.len() {
        let Some(bone) = at.and_then(|n| bones.get(n)) else { break };
        stand = Held { at: bone.at, turn: bone.turn }.stand(&Matrix::IDENTITY).compose(&stand);
        at = usize::try_from(bone.parent).ok();
    }
    stand
}

impl Other {
    /// Where this side is once the steered one went from `was` to `now`:
    /// moved by as much in the model.
    fn follows(&self, side: &Held, was: &Held, now: &Held) -> Held {
        let own = |held: &Held| held.stand(&Matrix::IDENTITY);
        let moved = self.by.compose(&own(now)).compose(&invert(&self.by.compose(&own(was))));
        let to = moved.compose(&own(side));
        Held { at: to.position, turn: matrix_rotation([to.forward, to.left, to.up], 1.0) }
    }

    /// What to write here once the steered one went from `was` to `now`.
    pub(super) fn writes(&self, doc: &TagDoc, tag: TagId, was: &Held, now: &Held) -> Result<Vec<(u32, Vec<f32>)>, String> {
        let side = Held { at: floats(doc, tag, self.at)?, turn: turn_of(doc, tag, self.axes)? };
        let to = self.follows(&side, was, now);
        let mut out = vec![(self.at, to.at.to_vec())];
        if now.turn != was.turn {
            out.push((self.axes, axes_of(to.turn).to_vec()));
        }
        Ok(out)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The joint at `path` of the physics model `tag`, shown over the first
    /// model that uses it.
    pub(super) fn steer_joint(&mut self, tag: TagId, path: &str) -> Result<Place, String> {
        let side = Side::at(path).ok_or("It is not a joint's place")?;
        let doc = self.shown_tags();
        let models = doc.tags().iter().filter(|t| t.group.0 == *b"hlmt");
        let uses = |model: TagId| doc.tag_refs(model, None).links.iter().any(|l| l.tag == tag);
        let of = models.map(|t| t.id).find(|&t| uses(t)).ok_or("No model of this level uses these physics")?;
        self.model_view.state_for(of);
        let mode = self.model_setup(of)?.target.mode;
        let bones = self.rest_bones(mode)?;
        let doc = self.shown_tags();
        let first = format!("{}+0x0", side.joint);
        let entry = address(doc, tag, &first)?;
        let ends = |side: Side| -> Result<(u32, Option<usize>), String> {
            let node = doc.read(tag, entry + NODES[side.body], 2).and_then(|b| b.try_into().ok()).map(i16::from_le_bytes).ok_or("its body cannot be read")?;
            // The bone of the model with the body's name, else its number.
            let bone = usize::try_from(node).ok().map(|n| {
                let name = name_at(doc, tag, &format!("nodes[{n}].name"));
                bones.iter().position(|b| name.is_some() && b.name == name).unwrap_or(n)
            });
            Ok((entry + AT[side.body], bone))
        };
        let (at, bone) = ends(side)?;
        let (other_at, other_bone) = ends(side.other())?;
        let (axes, other_axes) = (at - AXES, other_at - AXES);
        let by = invert(&rests(&bones, other_bone)).compose(&rests(&bones, bone));
        let called = |n: Option<usize>| n.and_then(|n| bones.get(n)).and_then(|b| b.name.clone());
        let name = name_at(doc, tag, &first).or_else(|| called(bone)).unwrap_or_default();
        Ok(Place {
            name: format!("the joint {name}").trim_end().to_owned(),
            camera: false,
            noun: "joint",
            tag,
            at,
            turn: Turned::Axes(axes),
            of,
            from: bone.map_or(Against::Model, Against::Bone),
            keeps: Keeps::Joint(Other { at: other_at, axes: other_axes, by }),
            off: refusal(doc, tag, at, Turned::Axes(axes), false).or_else(|| refusal(doc, tag, other_at, Turned::Axes(other_axes), false)),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::FRAC_PI_2;

    use super::*;

    fn close(a: V3, b: V3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn a_joint_is_found_by_either_bodys_place() {
        let second = Side { joint: "ragdoll_constraints[2].", body: 1 };
        assert_eq!(Side::at("ragdoll_constraints[2].header.frame_b.position"), Some(second));
        assert_eq!(Side::at("ragdoll_constraints[2].+0x64"), Some(second), "as the form names it");
        assert_eq!(Side::at("ragdoll_constraints[2].+0x30"), Some(second.other()));
        assert_eq!(Side::at("ball_and_socket_constraints[0].a_position"), Some(Side { joint: "ball_and_socket_constraints[0].", body: 0 }));
        assert!(!holds("ragdoll_constraints[2].header.frame_b.forward") && !holds("spheres[0].+0x30"));
    }

    /// The three lists keep a joint's sides in the same places.
    #[test]
    fn every_list_of_joints_starts_alike() {
        let phmo = tags::registry::Registry::builtin().group(map::FourCC(*b"phmo")).unwrap();
        for list in LISTS {
            let field = phmo.fields.iter().find(|f| f.name == list).unwrap();
            let tags::registry::Kind::Block(entry) = &field.kind else { panic!("{list} is a list") };
            for (names, at) in PLACES.iter().zip(AT) {
                let place = entry.fields.iter().find(|f| f.offset == at).unwrap();
                assert!(names.iter().any(|n| n.ends_with(place.name.as_str())), "{list} +{at:#x} is {}", place.name);
                let axes = entry.fields.iter().find(|f| f.offset == at - AXES).unwrap();
                assert!(axes.name.ends_with("forward"), "{list}: {}", axes.name);
            }
            for at in NODES {
                assert!(entry.fields.iter().any(|f| f.offset == at && f.name.starts_with("node_")), "{list} +{at:#x}");
            }
        }
    }

    #[test]
    fn three_axes_are_a_turn_and_back() {
        let turn = anim_edit::turn::unit([0.2, -0.4, 0.1, 0.8]);
        let axes = axes_of(turn);
        let [x, y, z] = [0, 3, 6].map(|n| [axes[n], axes[n + 1], axes[n + 2]]);
        assert!(square([x, y, z]));
        let back = axes_of(matrix_rotation([x, y, z], 1.0));
        assert!(axes.iter().zip(back).all(|(a, b)| (a - b).abs() < 1e-4), "{axes:?} {back:?}");
        assert!(!square([x, y, z.map(|v| -v)]), "a mirror's axes are no turn");
        assert!(!square([[0.0; 3]; 3]));
    }

    #[test]
    fn the_other_body_stays_joined() {
        // The second body's node stands two ahead of the first's, turned a
        // quarter to the left; they meet one ahead of the first.
        let (sin, cos) = (FRAC_PI_2 * 0.5).sin_cos();
        let bone = |parent, at, turn| RestBone { name: None, parent, at, turn };
        let bones = [bone(-1, [5.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]), bone(0, [2.0, 0.0, 0.0], [0.0, 0.0, sin, cos])];
        let (first, second) = (rests(&bones, Some(0)), rests(&bones, Some(1)));
        assert!(close(second.position, [7.0, 0.0, 0.0]) && close(second.forward, [0.0, 1.0, 0.0]), "{second:?}");
        assert_eq!(rests(&bones, None), Matrix::IDENTITY);
        let other = Other { at: 0, axes: 0, by: invert(&second).compose(&first) };
        let was = Held { at: [1.0, 0.0, 0.0], turn: [0.0, 0.0, 0.0, 1.0] };
        let side = Held { at: invert(&second).point([6.0, 0.0, 0.0]), turn: [0.0, 0.0, -sin, cos] };
        let mut now = was;
        now.moved(&first, [0.0, 0.5, 0.25]);
        now.turned(&first, [0.0, 0.0, 1.0], 0.3);
        let to = other.follows(&side, &was, &now);
        let (a, b) = (now.stand(&first), to.stand(&second));
        assert!(close(a.position, [6.0, 0.5, 0.25]), "{a:?}");
        assert!(close(a.position, b.position) && close(a.forward, b.forward) && close(a.up, b.up), "{a:?} {b:?}");
        // Nothing moved: it is where it was.
        assert!(close(other.follows(&side, &was, &was).at, side.at));
    }
}
