//! What becomes of a model's paint when faces are moved on its pictures: it
//! goes along, on every picture they share, so the model looks as it did
//! (docs/apps/studio/design/model.md, "Wrap"). The pixels are
//! `bitmap_edit::carry`'s; which faces go, which stay and what each picture
//! holds are found here. All that can refuse it does so before anything is
//! changed.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use bitmap_edit::carry::{Holds, Moved, carry};
use bitmap_edit::{Document, LayerId};
use geometry_edit::mesh_edit::{FaceId, Mesh};
use geometry_edit::{GeometrySession, Target as MeshTarget, TargetKind};
use map::TagId;
use tags::PixelFormat;

use super::laid::{Laid, Made, lain_on};
use super::wrap_edit::{Change, Key};
use crate::app::App;
use crate::app::bitmap_preview::{NormalAxes, Role, role_of};
use crate::app::frame::plural;
use crate::app::pixels::tag_text;

/// The most rings of pixels round what moved.
pub(crate) const MOST_ROOM: u32 = 16;
/// How many there are unless another number is asked for.
const ROOM: u32 = 2;

/// What becomes of the paint of faces that move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Paint {
    /// It goes with them, with so many rings of pixels round it.
    Along { room: u32 },
    /// They show what is painted where they go.
    Stays,
}

impl Default for Paint {
    fn default() -> Self {
        Self::Along { room: ROOM }
    }
}

/// A picture as it is once its paint went along.
pub(in crate::app) enum Repainted {
    /// The pixels of one that has no layers.
    Flat(Vec<u8>),
    /// One that is painted in layers, each of which went along.
    Layers(Box<Document>),
}

/// Pictures to repaint, whole.
pub(in crate::app) type Repaint = Vec<(TagId, LayerId, Repainted)>;

type Lies = [[f32; 2]; 3];

/// Where the triangles of face `f` lie.
fn lies(mesh: &Mesh, f: FaceId) -> Vec<Lies> {
    let uv: Vec<[f32; 2]> = mesh.face_corners(f).iter().map(|c| c.uv).collect();
    (2..uv.len()).map(|n| [uv[0], uv[n - 1], uv[n]]).collect()
}

/// The triangles of a model by their materials: those that lie somewhere
/// else once it is changed, and those that don't.
#[derive(Default)]
struct Split {
    moved: Vec<(u16, Moved)>,
    stay: Vec<(u16, Lies)>,
}

impl Split {
    /// Those of `was`, which will be `now` when it is changed.
    fn add(&mut self, was: &Mesh, now: Option<&Mesh>) {
        for f in was.face_ids() {
            let (material, before) = (was.face_material(f), lies(was, f));
            match now.map(|m| lies(m, f)).filter(|after| *after != before) {
                Some(after) => self.moved.extend(before.into_iter().zip(after).map(|(was, now)| (material, Moved { was, now }))),
                None => self.stay.extend(before.into_iter().map(|t| (material, t))),
            }
        }
    }
}

/// A picture to repaint: what goes with the faces on it, and what stays.
struct Want {
    bitmap: TagId,
    image: usize,
    /// What the material uses it for.
    name: String,
    moved: Vec<Moved>,
    stay: Vec<Lies>,
}

/// The pictures the faces that move show, and the names of those that repeat
/// over the model: their paint is no face's own, so it is left.
fn wants(made: &[Made], split: &Split) -> (Vec<Want>, BTreeSet<String>) {
    let of: HashMap<u16, &Made> = made.iter().map(|m| (m.material, m)).collect();
    let (mut out, mut repeat) = (Vec::<Want>::new(), BTreeSet::new());
    let movers: BTreeSet<u16> = split.moved.iter().map(|(m, _)| *m).collect();
    for sheet in movers.iter().filter_map(|m| of.get(m)).flat_map(|m| &m.sheets) {
        if sheet.tile.unwrap_or_default().times != [1.0; 2] {
            repeat.insert(sheet.name.clone());
        } else if !out.iter().any(|w| (w.bitmap, w.image) == (sheet.bitmap, sheet.image)) {
            out.push(Want { bitmap: sheet.bitmap, image: sheet.image, name: sheet.name.clone(), moved: Vec::new(), stay: Vec::new() });
        }
    }
    for want in &mut out {
        // How each material lays the picture, once for each way it does.
        let ways = |material: u16| {
            let mut ways = Vec::new();
            for sheet in of.get(&material).into_iter().flat_map(|m| &m.sheets) {
                let tile = sheet.tile.unwrap_or_default();
                if (sheet.bitmap, sheet.image) == (want.bitmap, want.image) && !ways.contains(&tile) {
                    ways.push(tile);
                }
            }
            ways
        };
        let known: HashMap<u16, Vec<_>> = of.keys().map(|m| (*m, ways(*m))).collect();
        let ways = |m: &u16| known.get(m).into_iter().flatten();
        let moved = split.moved.iter().flat_map(|(m, t)| ways(m).map(move |w| Moved { was: t.was.map(|p| w.at(p)), now: t.now.map(|p| w.at(p)) }));
        let stay = split.stay.iter().flat_map(|(m, t)| ways(m).map(move |w| t.map(|p| w.at(p))));
        (want.moved, want.stay) = (moved.collect(), stay.collect());
    }
    (out, repeat)
}

/// What the pixels of a picture of colours hold, that a material uses as
/// `name`: bumps by that, or by what the bitmap itself says it is for.
fn holds(name: &str, role: &Role) -> Result<Holds, &'static str> {
    match role {
        Role::Bump(NormalAxes::Rg) => Ok(Holds::Bumps),
        Role::Bump(NormalAxes::Gb) => Err("its bumps are kept in a way Studio does not turn"),
        _ if matches!(name, "Bump map" | "Normal map") => Ok(Holds::Bumps),
        _ => Ok(Holds::Colours),
    }
}

/// What is not shown of a model wears its pictures too.
#[derive(Default)]
pub(super) struct Rest {
    at: Option<Key>,
    /// Every material of it.
    pub(super) made: Vec<Made>,
    /// The meshes of the versions that are not shown.
    hidden: Vec<(MeshTarget, Arc<Mesh>)>,
    /// How many of those can't be read.
    missing: usize,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The pictures of the model `tag` shows as they are once `changes` are
    /// done to its meshes, and what is to be said of them.
    pub(super) fn paint_along(&mut self, tag: TagId, changes: &[Change], paint: Paint) -> Result<(Repaint, Vec<String>), String> {
        let Paint::Along { room } = paint else { return Ok(Default::default()) };
        let mut split = Split::default();
        for (_, was, now) in changes {
            split.add(was, now.as_ref());
        }
        if split.moved.is_empty() {
            return Ok(Default::default());
        }
        self.read_rest(tag)?;
        let rest = &self.model_view.wraps.rest;
        for (target, mesh) in &rest.hidden {
            // One that is in hand is as it was edited.
            split.add(self.modeling.session.mesh(*target).unwrap_or(mesh), None);
        }
        let (wants, repeat) = wants(&rest.made, &split);
        let mut said = Vec::new();
        if rest.missing > 0 {
            said.push(format!("{} that are not shown can't be read, so what they wear may have changed", plural(rest.missing, "version", "versions")));
        }
        if !repeat.is_empty() {
            let names: Vec<&str> = repeat.iter().map(String::as_str).collect();
            said.push(format!("Not painted, as it repeats over the model: {}", names.join(", ")));
        }
        let mut out = Vec::new();
        for want in wants {
            let (picture, kept) = self.carried(&want, room)?;
            if kept > 0 {
                let name = self.shown_tags().tag(want.bitmap).map_or(want.name.as_str(), |t| t.name.rsplit('\\').next().unwrap_or(&t.name));
                said.push(format!("{} of {name} kept their paint, as other faces of the model show them", plural(kept, "dot", "dots")));
            }
            let at = LayerId::new(want.image as u32, 0, 0);
            if matches!(picture, Repainted::Layers(_)) {
                let text = tag_text(&self.textures.open[&want.bitmap].name);
                let small = self.copies_with_paint(&text, at);
                if small > 0 {
                    let name = text.rsplit('\\').next().unwrap_or(&text);
                    said.push(format!("{} of {name} have paint of their own, which stays where it is", plural(small, "smaller copy", "smaller copies")));
                }
            }
            out.push((want.bitmap, at, picture));
        }
        Ok((out, said))
    }

    /// `laid`, the model `tag` shows, with where the versions of its parts
    /// that are not shown lie on its pictures taken too, when they do.
    pub(crate) fn laid_by_hidden(&mut self, tag: TagId, laid: &Laid) -> Result<Option<Laid>, String> {
        self.read_rest(tag)?;
        let mut all = self.hidden_on(&self.model_view.wraps.rest.made, laid.material);
        if all.is_empty() {
            return Ok(None);
        }
        all.extend(laid.others());
        Ok(Some(laid.clone().with_others(all)))
    }

    /// `laid` as it is once its material has pictures of its own: only
    /// versions that are not shown can wear those too.
    pub(super) fn laid_on_its_own(&mut self, tag: TagId, laid: &Laid) -> Result<Laid, String> {
        self.read_rest(tag)?;
        let made = &self.model_view.wraps.rest.made;
        let shader = made.iter().find(|m| m.material == laid.material).map(|m| &m.shader);
        let ours: Vec<Made> = made.iter().filter(|m| Some(&m.shader) == shader).cloned().collect();
        Ok(laid.clone().with_others(self.hidden_on(&ours, laid.material)))
    }

    /// Where the versions that were found not to be shown lie on the
    /// pictures of `material`, the materials being `made`.
    fn hidden_on(&self, made: &[Made], material: u16) -> HashSet<u32> {
        let session = &self.modeling.session;
        let faces = self.model_view.wraps.rest.hidden.iter().flat_map(move |(target, mesh)| {
            let mesh = session.mesh(*target).unwrap_or(mesh);
            mesh.face_ids().flat_map(move |f| lies(mesh, f).into_iter().map(move |t| (mesh.face_material(f), t)))
        });
        lain_on(made, material, faces)
    }

    /// `want`'s picture repainted, and how many of its pixels were others'.
    fn carried(&mut self, want: &Want, room: u32) -> Result<(Repainted, usize), String> {
        self.ensure_bitmap(want.bitmap)?;
        let open = &self.textures.open[&want.bitmap];
        let name = open.name.rsplit('\\').next().unwrap_or(&open.name).to_owned();
        let fail = |why: &str| format!("{name} can't be repainted: {why}. Have the paint stay to move the faces alone");
        if self.textures.stroke == Some(want.bitmap) {
            return Err(fail("something is being drawn on it"));
        }
        let info = open.images.get(want.image).ok_or_else(|| fail("it has no such picture"))?;
        if let Some(why) = &info.error {
            return Err(fail(why));
        }
        if let Some(why) = &info.locked {
            return Err(fail(why));
        }
        let holds = if info.source.as_ref().is_some_and(|s| s.format == PixelFormat::P8Bump) {
            Holds::Bumps
        } else {
            holds(&want.name, &role_of(open.usage, &open.name)).map_err(fail)?
        };
        let at = LayerId::new(want.image as u32, 0, 0);
        let layer = open.bitmap.layer(at).ok_or_else(|| fail("its pixels are not there"))?;
        let (w, h) = (layer.canvas.width(), layer.canvas.height());
        if (w, h) != (info.width, info.height) {
            return Err(fail("this level has a smaller copy of it alone"));
        }
        let tag = tag_text(&open.name);
        if self.picture_has_layers(&tag, at) {
            let carry = |d: &mut Document| d.carry(&want.moved, &want.stay, room, holds);
            let (made, kept) = self.picture_as_if(&tag, at, carry).map_err(|e| fail(&e))?;
            return Ok((Repainted::Layers(Box::new(made)), kept));
        }
        let layer = self.textures.open[&want.bitmap].bitmap.layer(at).ok_or_else(|| fail("its pixels are not there"))?;
        let done = carry(w, h, &layer.canvas.to_rgba(), &want.moved, &want.stay, room, holds).map_err(|e| fail(&e.to_string()))?;
        Ok((Repainted::Flat(done.rgba), done.kept))
    }

    /// Reads what else of `tag`'s model wears its pictures, once for what is
    /// shown. The farther copies of the parts that are shown are left out:
    /// they go with the near ones (`wrap_far.rs`).
    pub(super) fn read_rest(&mut self, tag: TagId) -> Result<(), String> {
        let targets = self.wrap_targets(tag)?;
        let Some(key) = self.model_view.wraps.key().cloned() else { return Ok(()) };
        if self.model_view.wraps.rest.at.as_ref() == Some(&key) {
            return Ok(());
        }
        let mode = key.2;
        let on = |section: &usize| targets.iter().any(|t| t.index as usize == *section);
        let (shown, others): (Vec<_>, Vec<_>) = self.model_copies(mode)?.into_iter().partition(|c| c.sections.first().is_some_and(on));
        let shown: BTreeSet<usize> = shown.into_iter().flat_map(|c| c.sections).collect();
        let hidden: BTreeSet<usize> = others.into_iter().flat_map(|c| c.sections).filter(|s| !shown.contains(s)).collect();
        let made = self.disc().read(("model materials", u64::from(mode.0)), || Ok(self.all_materials(mode)))?;
        let hidden: Vec<MeshTarget> = hidden.into_iter().map(|section| MeshTarget::new(TargetKind::ModeSection, mode, section as u32)).collect();
        let read = if hidden.is_empty() { Vec::new() } else { self.read_meshes("hidden meshes", &hidden)? };
        let mut rest = Rest { made, at: Some(key), ..Rest::default() };
        let mut session = GeometrySession::default();
        for (target, read) in hidden.into_iter().zip(read) {
            if let Ok(read) = read {
                session.open_read(read);
            }
            match session.mesh(target) {
                Some(mesh) => rest.hidden.push((target, mesh.clone())),
                None => rest.missing += 1,
            }
        }
        self.model_view.wraps.rest = rest;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::laid::{Sheet, Tile};
    use super::*;
    use geometry_edit::mesh_edit::{MeshOp, SelectHow, SelectMode, fixtures};

    fn sheet(name: &str, bitmap: u32, tile: Option<Tile>) -> Sheet {
        Sheet { name: name.to_owned(), bitmap: TagId(bitmap), image: 0, tile }
    }

    /// Two faces beside each other, the first of which goes across.
    fn split() -> (Split, u16) {
        let was = fixtures::grid(2, 1, 1.0);
        let first = was.face_ids().next().unwrap();
        let mut now = was.clone();
        now.apply(&MeshOp::Mode { mode: SelectMode::Face }).unwrap();
        now.apply(&MeshOp::Select { ids: vec![first.0], how: SelectHow::Set }).unwrap();
        now.apply(&MeshOp::UvTransform { matrix: [[1.0, 0.0, 0.25], [0.0, 1.0, 0.0]] }).unwrap();
        let mut split = Split::default();
        split.add(&was, Some(&now));
        (split, was.face_material(first))
    }

    #[test]
    fn a_face_that_lies_elsewhere_moved_and_the_rest_stay() {
        let (mut split, _) = split();
        assert_eq!((split.moved.len(), split.stay.len()), (2, 2), "a face of four corners is two triangles");
        for (_, m) in &split.moved {
            assert!((0..3).all(|c| (m.now[c][0] - m.was[c][0] - 0.25).abs() < 1e-6 && m.now[c][1] == m.was[c][1]));
        }
        split.add(&fixtures::grid(1, 1, 1.0), None);
        assert_eq!((split.moved.len(), split.stay.len()), (2, 4), "what is not changed stays");
    }

    #[test]
    fn every_picture_that_lies_once_is_painted_and_one_that_repeats_is_not() {
        let (split, material) = split();
        let twice = Tile { times: [4.0; 2], from: [0.0; 2] };
        let made = [
            Made {
                material,
                shader: String::new(),
                sheets: vec![sheet("Base map", 1, Some(Tile::default())), sheet("Bump map", 2, None), sheet("Detail map", 3, Some(twice)), sheet("Self-illumination map", 1, Some(Tile::default()))],
            },
            Made { material: material + 1, shader: String::new(), sheets: vec![sheet("Base map", 4, None)] },
        ];
        let (wants, repeat) = wants(&made, &split);
        assert_eq!(wants.iter().map(|w| (w.bitmap.0, w.moved.len(), w.stay.len())).collect::<Vec<_>>(), [(1, 2, 2), (2, 2, 2)], "each once, though two uses show it");
        assert_eq!(repeat.into_iter().collect::<Vec<_>>(), ["Detail map"]);
    }

    #[test]
    fn a_picture_another_material_shows_keeps_what_that_has_there() {
        let (mut split, material) = split();
        let there = [[0.5, 0.5], [0.75, 0.5], [0.75, 0.75]];
        split.stay.push((material + 1, there));
        let over = Tile { times: [1.0; 2], from: [0.5, 0.0] };
        let made = [material, material + 1].map(|m| Made { material: m, shader: String::new(), sheets: vec![sheet("Base map", 1, (m != material).then_some(over))] });
        let (wants, _) = wants(&made, &split);
        assert_eq!(wants.len(), 1);
        assert_eq!(wants[0].stay.last(), Some(&there.map(|p| [p[0] + 0.5, p[1]])), "where its own material lays it");
    }

    #[test]
    fn bumps_are_known_by_what_they_are_used_for() {
        let of = |name: &str, usage: Option<u16>, path: &str| holds(name, &role_of(usage, path));
        assert!(matches!(of("Bump map", None, "a\\plain"), Ok(Holds::Bumps)));
        assert!(matches!(of("Picture", None, "a\\crate_bump"), Ok(Holds::Bumps)), "by its own name");
        assert!(matches!(of("Picture", Some(2), "a\\plain"), Ok(Holds::Bumps)));
        assert!(matches!(of("Base map", None, "a\\plain"), Ok(Holds::Colours)));
        assert!(of("Bump map", Some(9), "a\\plain").is_err(), "it lies in other channels");
    }
}
