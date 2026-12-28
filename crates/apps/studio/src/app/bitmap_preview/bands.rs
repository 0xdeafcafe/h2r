//! A stripe on what wears the picture in front ([`bitmap_edit::Stripe`];
//! docs/apps/studio/design/picture.md, "A stripe"): the thing's parts by
//! name, for the ones a stripe skips, how far it goes along each way, and
//! the lines of the bands on the picture and on the thing. The page and
//! `pixels.stripe` both lay one here.

use std::collections::BTreeSet;

use bitmap_edit::unwrap::Line;
use bitmap_edit::{BandLine, NodeId, Place, Stripe};
use scenario_edit::geometry;

use super::{App, Mesh, Skin, Subject};
use crate::app::model_view::{self, Orbit};

/// Centimetres to a unit of the world.
pub(crate) const CM: f32 = 304.8;
/// What a piece of the picture is called where a stripe skips it, before its
/// number from 1.
const PIECE: &str = "piece ";
/// With more lines than this the ones behind the thing are drawn too.
const MOST: usize = 4000;
/// How far from the nearest surface a line is still on it, as a share of the
/// thing's longest side.
const NEAR: f32 = 0.004;

/// Where a stripe lies.
#[derive(Clone, Debug, Default)]
pub(crate) struct Striped {
    /// The faces it is on, and how many pieces of the picture they are in.
    pub faces: Vec<u32>,
    pub pieces: usize,
    pub lines: Vec<BandLine>,
}

impl Striped {
    pub(crate) fn on_picture(&self) -> Vec<Line> {
        self.lines.iter().map(|l| l.on_picture).collect()
    }
}

/// A bone's name in words: `frame_front_grip` is `front grip`.
fn part_words(bone: &str) -> String {
    let plain = bone.trim().replace('_', " ");
    let cut = ["frame ", "b ", "bip01 ", "bone "]
        .iter()
        .find_map(|p| plain.strip_prefix(p));
    cut.unwrap_or(&plain).trim().to_owned()
}

impl Skin {
    /// Says which part of the thing each face is of: the bone that moves its
    /// first corner the most, `bones` having it for each place of `mesh`.
    pub(super) fn named(mut self, mesh: &Mesh, bones: &[u8], names: &[Option<String>]) -> Self {
        let words: Vec<Option<String>> = names
            .iter()
            .map(|n| n.as_deref().map(part_words).filter(|w| !w.is_empty()))
            .collect();
        let part = |face: &usize| {
            let corner = mesh.triangles.get(*face)?.0[0] as usize;
            words.get(usize::from(*bones.get(corner)?))?.clone()
        };
        let each: Vec<Option<String>> = self.triangles.iter().map(part).collect();
        let used: BTreeSet<&String> = each.iter().flatten().collect();
        let parts: Vec<String> = used.into_iter().cloned().collect();
        let at = |name: &String| parts.binary_search(name).ok().map(|n| n as u16);
        self.part_of = each.iter().map(|p| p.as_ref().and_then(at)).collect();
        self.parts = parts;
        self
    }

    /// The parts of the thing that have a name and show the picture.
    pub(crate) fn parts(&self) -> &[String] {
        &self.parts
    }

    /// What the piece of the picture that face `n` is in is called.
    pub(crate) fn piece_name(&self, n: u32) -> Option<String> {
        let piece = self.unwrap.piece_of(n as usize)?;
        Some(format!("{PIECE}{}", piece + 1))
    }

    /// Whether `name` is a part or a piece this thing has.
    pub(crate) fn has_part(&self, name: &str) -> bool {
        self.parts.iter().any(|p| p == name) || self.piece_named(name).is_some()
    }

    fn piece_named(&self, name: &str) -> Option<u32> {
        let n: u32 = name.strip_prefix(PIECE)?.parse().ok()?;
        n.checked_sub(1).filter(|n| *n < self.unwrap.pieces())
    }

    /// Which faces a stripe with `skips` leaves alone.
    fn leaves(&self, skips: &[String]) -> Vec<bool> {
        if skips.is_empty() {
            return Vec::new();
        }
        let parts: Vec<u16> = (0u16..)
            .zip(&self.parts)
            .filter(|(_, p)| skips.contains(p))
            .map(|(n, _)| n)
            .collect();
        let pieces: Vec<u32> = skips.iter().filter_map(|s| self.piece_named(s)).collect();
        let left = |n: usize| {
            let part = self.part_of.get(n).copied().flatten();
            part.is_some_and(|p| parts.contains(&p))
                || self.unwrap.piece_of(n).is_some_and(|p| pieces.contains(&p))
        };
        (0..self.unwrap.faces().len()).map(left).collect()
    }

    /// How far the thing goes along `along`: from where to where.
    pub(crate) fn reach(&self, along: [f32; 3]) -> [f32; 2] {
        let way = geometry::normalize(along);
        let (lo, hi) = self.bounds;
        (0..8usize).fold([f32::MAX, f32::MIN], |[least, most], n| {
            let at = std::array::from_fn(|k| if n >> k & 1 == 0 { lo[k] } else { hi[k] });
            let d = geometry::dot(at, way);
            [least.min(d), most.max(d)]
        })
    }

    /// The way the thing is longest: 0 to 2 for x, y and z.
    pub(crate) fn longest(&self) -> usize {
        let (lo, hi) = self.bounds;
        (1..3).fold(0, |b, k| if hi[k] - lo[k] > hi[b] - lo[b] { k } else { b })
    }

    /// Where `stripe` lies.
    pub(crate) fn striped(&self, stripe: &Stripe) -> Result<Striped, String> {
        let leave = self.leaves(&stripe.skips);
        let faces = self
            .map
            .stripe_faces(stripe, &leave)
            .map_err(|e| e.to_string())?;
        let alone = |n: u32, k: usize| self.ends.get(n as usize).is_some_and(|e| e[k]);
        let lines = self
            .map
            .stripe_lines(stripe, &faces, alone)
            .map_err(|e| e.to_string())?;
        let pieces: BTreeSet<u32> = faces
            .iter()
            .filter_map(|n| self.unwrap.piece_of(*n as usize))
            .collect();
        Ok(Striped {
            pieces: pieces.len(),
            faces,
            lines,
        })
    }

    /// The numbers of the lines that are not behind the thing, and where
    /// each is, in the picture of it that is drawn from `orbit` (0 to 1 from
    /// the top left).
    pub(crate) fn seen_bands(
        &self,
        lines: &[BandLine],
        orbit: &Orbit,
        size: [u32; 2],
    ) -> Vec<(usize, Line)> {
        let at = |p| self.seen_at(orbit, size, p);
        let there: Vec<(usize, Line)> = lines
            .iter()
            .enumerate()
            .filter_map(|(n, l)| Some((n, [at(l.on_model[0])?, at(l.on_model[1])?])))
            .collect();
        if there.len() > MOST {
            return there;
        }
        let middle = |n: usize| {
            let [a, b] = lines[n].on_model;
            std::array::from_fn::<f32, 3, _>(|k| (a[k] + b[k]) * 0.5)
        };
        // One that is nowhere in the picture meets nothing there.
        let middles: Vec<[f32; 2]> = there
            .iter()
            .map(|(n, _)| at(middle(*n)).unwrap_or([-1.0; 2]))
            .collect();
        let met = self.met_along(orbit, size, &middles);
        let (lo, hi) = self.bounds;
        let near = (0..3).map(|k| hi[k] - lo[k]).fold(0.0, f32::max) * NEAR;
        let seen = there.into_iter().zip(met).filter(|((n, _), met)| {
            met.is_some_and(|m| {
                let on = middle(*n);
                let off: f32 = (0..3).map(|k| (m.at[k] - on[k]).powi(2)).sum();
                off.sqrt() <= near
            })
        });
        seen.map(|(l, _)| l).collect()
    }

    /// Where the place `p` of the thing is seen.
    pub(crate) fn seen_at(&self, orbit: &Orbit, size: [u32; 2], p: [f32; 3]) -> Option<[f32; 2]> {
        let camera = self.camera(orbit, size);
        let aspect = size[0].max(1) as f32 / size[1].max(1) as f32;
        model_view::project(&camera, aspect, p).map(|(uv, _)| uv)
    }

    /// How far along `along` the thing is dragged by a point across `room`
    /// and by one down it, taken hold of at `p`, where it looks to `facing`:
    /// as far as the surface there goes, so what is held stays under the
    /// pointer. Where the surface goes no way along it, or is seen from its
    /// edge, as far as the way itself goes on the screen. `None` when that
    /// goes straight away from the eye.
    pub(crate) fn drag_along(
        &self,
        orbit: &Orbit,
        size: [u32; 2],
        room: [f32; 2],
        p: [f32; 3],
        facing: [f32; 3],
        along: [f32; 3],
    ) -> Option<[f32; 2]> {
        let way = geometry::normalize(along);
        let [from, to] = self.reach(along);
        let by = ((to - from) * 0.01).max(1e-4);
        let a = self.seen_at(orbit, size, p)?;
        // How far on the screen a unit of the world along `d` goes.
        let went = |d: [f32; 3]| {
            let ahead = std::array::from_fn(|k| p[k] + d[k] * by);
            let b = self.seen_at(orbit, size, ahead)?;
            Some([0, 1].map(|i| (b[i] - a[i]) * room[i] / by))
        };
        // Less than a point of the screen for 5% of the thing is no way to
        // drag it.
        let sound = |s: &[f32; 2]| s[0].hypot(s[1]) * 20.0 <= to - from;
        let across = geometry::cross(facing, way);
        // The surface goes along it by more than a tenth.
        if geometry::dot(across, across) > 0.01 {
            let across = geometry::normalize(across);
            let down = geometry::normalize(geometry::cross(across, facing));
            // Along `across` nothing changes, so only `down` counts.
            let (u, v) = (went(across)?, went(down)?);
            let area = v[0] * u[1] - v[1] * u[0];
            let far = geometry::dot(down, way) / area;
            let on = [u[1] * far, -u[0] * far];
            if on.iter().all(|s| s.is_finite()) && sound(&on) {
                return Some(on);
            }
        }
        let v = went(way)?;
        let long = v[0] * v[0] + v[1] * v[1];
        Some(v.map(|c| c / long)).filter(|s| s.iter().all(|s| s.is_finite()) && sound(s))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Whether what wears the picture in front is a weapon: its longest way
    /// is called by its barrel.
    pub(crate) fn bitmap_preview_is_weapon(&mut self) -> bool {
        let Some(tag) = self.pixels.tag.clone() else {
            return false;
        };
        if !self.bitmap_preview_users_known(&tag) {
            return false;
        }
        let users = self.bitmap_users(&tag).unwrap_or_default();
        matches!(self.bitmap_preview_subject(&users), Subject::User(key) if key.starts_with("weap:"))
    }

    /// Lays `stripe` on layer `id`, or on a new one over layer `over`: one
    /// step, or one with the rest of `run`. Answers the layer, which is then
    /// the picked one.
    pub(crate) fn stripe_lay(
        &mut self,
        run: Option<u64>,
        id: Option<NodeId>,
        over: Option<NodeId>,
        stripe: &Stripe,
        skin: &Skin,
    ) -> Result<NodeId, String> {
        let leave = skin.leaves(&stripe.skips);
        let to = self.picture_edit(run, |d| {
            if let Some(id) = id {
                return d.set_stripe(id, stripe, &skin.map, &leave).map(|_| id);
            }
            let place = over
                .filter(|id| d.node(*id).is_some())
                .map_or(Place::Top, Place::Above);
            let made = d.add_stripe("Stripe", stripe, &skin.map, &leave, place)?;
            Ok(made.0)
        })?;
        let nodes = self.pixels.doc.as_ref().map(|d| d.picture().nodes());
        if let Some(n) = nodes.and_then(|nodes| nodes.iter().position(|n| n.id == to)) {
            self.pixels.active = n;
        }
        Ok(to)
    }

    /// The stripe the picked layer is.
    pub(crate) fn stripe_picked(&self) -> Option<(NodeId, Stripe)> {
        let node = self
            .pixels
            .doc
            .as_ref()?
            .picture()
            .nodes()
            .get(self.pixels.active)?;
        Some((node.id, node.stripe.clone()?))
    }
}

#[cfg(test)]
mod tests {
    use bitmap_edit::Around;

    use super::super::{Shape, shape_mesh};
    use super::*;
    use crate::app::model_view::Preset;

    const SIZE: [u32; 2] = [200, 200];

    fn ring(along: [f32; 3], at: f32) -> Stripe {
        Stripe {
            around: Around::Round,
            along,
            facing: [0.0, 0.0, 1.0],
            bands: vec![at],
            wide: 0.2,
            edge: 0.0,
            colour: [255, 0, 0, 255],
            wear: 0.0,
            skips: Vec::new(),
        }
    }

    /// A box whose near and far faces are of one bone and the rest of
    /// another.
    fn boxed() -> Skin {
        let mesh = shape_mesh(Shape::Cube);
        let bones: Vec<u8> = (0..mesh.positions.len())
            .map(|n| u8::from(n >= 8))
            .collect();
        let names = [
            Some("frame_front_grip".to_owned()),
            Some("b_sight".to_owned()),
        ];
        Skin::new(&mesh, &[], [32, 32])
            .unwrap()
            .named(&mesh, &bones, &names)
    }

    #[test]
    fn a_stripe_skips_the_parts_and_the_pieces_it_is_told_to() {
        let skin = boxed();
        assert_eq!(skin.parts(), ["front grip", "sight"]);
        let mut s = ring([0.0, 0.0, 1.0], 0.0);
        let all = skin.striped(&s).unwrap();
        assert_eq!(all.faces.len(), 8, "round the four sides");
        s.skips = vec!["front grip".to_owned()];
        assert_eq!(skin.striped(&s).unwrap().faces.len(), 4);
        let piece = skin.piece_name(all.faces[0]).unwrap();
        assert!(skin.has_part(&piece) && !skin.has_part("piece 99") && !skin.has_part("stock"));
        s.skips = vec![piece];
        assert!(skin.striped(&s).unwrap().faces.len() < 8);
    }

    #[test]
    fn a_thing_is_as_long_as_its_box_along_any_way() {
        let skin = boxed();
        assert_eq!(skin.reach([0.0, 3.0, 0.0]), [-0.5, 0.5]);
        let [from, to] = skin.reach([1.0, 1.0, 0.0]);
        assert!((to - from - 2f32.sqrt()).abs() < 1e-4);
        assert_eq!(skin.longest(), 0, "the first of what is as long");
    }

    /// The lines at the back are left out, and a drag along the way seen
    /// from the side moves as far as the pointer.
    #[test]
    fn a_ring_is_seen_from_the_near_side_and_dragged_along() {
        let skin = boxed();
        // From high enough that the top is not seen from its edge.
        let orbit = Orbit { pitch: 0.7, ..Orbit::from(Preset::ThreeQuarter) };
        let along = [0.0, 0.0, 1.0];
        let laid = skin.striped(&ring(along, 0.0)).unwrap();
        let seen = skin.seen_bands(&laid.lines, &orbit, SIZE).len();
        assert!(
            seen > 0 && seen < laid.lines.len(),
            "{seen} of {}",
            laid.lines.len()
        );

        let by = skin
            .drag_along(&orbit, SIZE, [200.0; 2], [0.5, 0.0, 0.0], [1.0, 0.0, 0.0], along)
            .unwrap();
        let (a, b) = (
            skin.seen_at(&orbit, SIZE, [0.5, 0.0, 0.0]).unwrap(),
            skin.seen_at(&orbit, SIZE, [0.5, 0.0, 0.1]).unwrap(),
        );
        let went = (0..2).map(|i| (b[i] - a[i]) * 200.0 * by[i]).sum::<f32>();
        assert!((went - 0.1).abs() < 0.01, "{went}");
        // Straight across the screen it goes askew over the top, and is
        // still under the pointer.
        let (top, up, side) = ([0.0, 0.0, 0.5], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let by = skin.drag_along(&orbit, SIZE, [200.0; 2], top, up, side).unwrap();
        let from = skin.seen_at(&orbit, SIZE, top).unwrap();
        let met = skin.met(&orbit, SIZE, [from[0] + 0.003, from[1]]).unwrap();
        assert!((met.at[2] - 0.5).abs() < 1e-3, "it is on the top still");
        let went = 0.6 * by[0];
        assert!((met.at[0] - went).abs() < went.abs() * 0.1, "{} and {went}", met.at[0]);
        let down = Orbit {
            yaw: 0.0,
            pitch: 0.0,
            zoom: 1.0,
            on: None,
            moved: [0.0; 3],
            held: None,
        };
        assert_eq!(
            skin.drag_along(&down, SIZE, [200.0; 2], [0.5, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
            None,
            "it goes away from the eye"
        );
    }
}
