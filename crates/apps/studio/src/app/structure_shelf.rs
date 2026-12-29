//! The player's pack of structures as the Library lists it
//! (docs/apps/studio/structure-pack.md, "In Studio's Library"): its list and
//! its pictures, kept until `h2 structures pack` writes it again. Standing
//! one in the open map is `app::standing`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::SystemTime;

use starter_map::placed::Pack;
use structure_pack::{Joint, JointKind, Stand};

use super::App;
use super::map_cards;
use super::map_pack::Picture;

/// A picture is this many times smaller each way in the Library.
const SMALLER: u32 = 6;
/// A structure let go of faces whoever put it there, to this many degrees.
const STEP: f32 = 15.0;

/// What is kept of the pack between frames.
#[derive(Default)]
pub(crate) struct StructureShelf {
    /// When the list was written, its size, and what it said.
    read: Option<((SystemTime, u64), Result<Arc<Pack>, String>)>,
    pub(crate) picked: Option<String>,
    /// One let go by a matching opening stays where it was let go.
    pub(crate) loose: bool,
    /// The one carried over the picture now.
    pub(crate) coming: Option<Coming>,
    /// None means the marked file could not be read. Never retain its mesh here.
    pub(crate) ends: BTreeMap<String, Option<Vec<structure_pack::Joint>>>,
    /// By key. None for one that did not open.
    pictures: BTreeMap<String, Option<Arc<Picture>>>,
}

impl StructureShelf {
    pub(crate) fn picked_summary(&self) -> Option<&starter_map::placed::Summary> {
        let pack = self.read.as_ref()?.1.as_ref().ok()?;
        Some(&pack.index.get(self.picked.as_deref()?)?.summary)
    }

    /// The picture of `key`, once [`App::read_structure_picture`] has read it.
    pub(crate) fn picture(&self, key: &str) -> Option<&Option<Arc<Picture>>> {
        self.pictures.get(key)
    }
}

impl App {
    /// The pack. None when the player has built none.
    pub(crate) fn structure_shelf(&mut self) -> Result<Option<Arc<Pack>>, String> {
        let data = self.data_root();
        let Some(stamp) = Pack::written(&data) else {
            self.structure_shelf = StructureShelf { loose: self.structure_shelf.loose, ..Default::default() };
            return Ok(None);
        };
        if !matches!(&self.structure_shelf.read, Some((was, _)) if *was == stamp) {
            let pack = Pack::open(&data).map(Arc::new).map_err(|e| e.to_string());
            self.structure_shelf = StructureShelf { read: Some((stamp, pack)), loose: self.structure_shelf.loose, ..Default::default() };
        }
        match &self.structure_shelf.read {
            Some((_, pack)) => pack.clone().map(Some),
            None => Ok(None),
        }
    }

    /// One local file per frame, prioritising the selected or visible item.
    pub(crate) fn read_ends(&mut self, pack: &Pack, key: &str) {
        let ends = pack.read(key).ok().map(|packed| packed.joints);
        self.structure_shelf.ends.insert(key.into(), ends);
    }

    /// Reads what someone standing before structure `key` of `pack` sees.
    pub(crate) fn read_structure_picture(&mut self, pack: &Pack, key: &str) {
        let large = map_cards::file_picture(&pack.picture_at(key));
        let small = large.and_then(|p| {
            let (rgba, w, h) = super::lipsync_face::downsample(&p.rgba, [p.width, p.height], SMALLER);
            super::flat_picture::picture(w, h, rgba)
        });
        self.structure_shelf.pictures.insert(key.to_owned(), small);
    }
}

/// How far two openings of one size may differ each way, in world units.
pub(crate) const SAME_SIZE: f32 = 0.001;
/// Ends of open edges this close are one.
const SEAM: f32 = 0.05;
/// How far from an opening a structure may be let go and still join it, more
/// than the opening's own size.
const REACH: f32 = 1.0;

/// The opening of a structure of the level that one let go joins.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Seam {
    pub stand: Stand,
    /// The structure it joins, and that one's opening.
    pub to: u32,
    pub opening: String,
    /// The corners of that opening in the level, round it from its foot, and
    /// how wide and high it is.
    pub frame: [[f32; 3]; 4],
    pub size: [f32; 2],
    /// The open edges of both lie on each other.
    pub shut: bool,
}

/// The corners of the opening `joint` of a structure that stands at `stand`:
/// along its foot, then back along its head. A storey's lie level.
fn frame(joint: &Joint, stand: &Stand) -> [[f32; 3]; 4] {
    let [half, high] = [joint.size[0] * 0.5, joint.size[1]];
    let level = joint.kind == JointKind::Storey;
    let corner = |side: f32, up: f32| {
        let off = if level {
            [side * half, (up - 0.5) * high, 0.0]
        } else {
            [-joint.out[1] * side * half, joint.out[0] * side * half, up * high]
        };
        stand.point(std::array::from_fn(|k| joint.at[k] + off[k]))
    };
    [corner(-1.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(-1.0, 1.0)]
}

/// A structure carried over the level: what letting go of it does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Coming {
    pub name: String,
    /// What it would join, and the name of the structure that has it.
    pub joins: Option<(Seam, String)>,
    /// How large a whole level is, once it is read.
    pub size: Option<[f32; 3]>,
}

/// `doorway-1` as a person reads it.
pub(crate) fn opening_name(joint: &Joint) -> String {
    let mut name = joint.name.replace('-', " ");
    if let Some(initial) = name.get_mut(..1) {
        initial.make_ascii_uppercase();
    }
    name
}

/// The free opening of `there` that a structure with the openings `own`,
/// let go at `at`, joins. The nearest one is taken, and of the structure's
/// own the one that turns it least from `turn`.
pub(crate) fn seam(own: &[Joint], there: &[(u32, Stand, &[Joint])], at: [f32; 3], turn: f32) -> Option<Seam> {
    let far = |a: [f32; 3], b: [f32; 3]| (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt();
    let taken = |id: u32, place: [f32; 3]| {
        let others = there.iter().filter(|(other, ..)| *other != id);
        others.flat_map(|(_, stand, ends)| ends.iter().map(|j| stand.point(j.at))).any(|p| far(p, place) <= SEAM)
    };
    let mut found: Option<(f32, f32, Seam)> = None;
    for (id, stand, ends) in there {
        for end in ends.iter() {
            let place = stand.point(end.at);
            // The pointer may be anywhere in the opening, not only at its foot.
            let up = if end.kind == JointKind::Storey { 0.0 } else { end.size[1] };
            let middle = [place[0], place[1], at[2].clamp(place[2], place[2] + up)];
            let away = far(middle, at);
            if away > end.size[0].max(end.size[1]) + REACH || taken(*id, place) {
                continue;
            }
            for mine in own.iter().filter(|mine| mine.fits(end, SAME_SIZE)) {
                let stand_here = mine.meet(end, stand);
                let off = (stand_here.turn - turn).rem_euclid(360.0);
                let off = off.min(360.0 - off);
                if found.as_ref().is_none_or(|(a, t, _)| (away, off) < (*a, *t)) {
                    let shut = mine.shuts(&stand_here, end, stand, SEAM);
                    let seam = Seam { stand: stand_here, to: *id, opening: opening_name(end), frame: frame(end, stand), size: end.size, shut };
                    found = Some((away, off, seam));
                }
            }
        }
    }
    found.map(|(.., seam)| seam)
}

/// The way from `at` to `eye`, in degrees from +x towards +y.
pub(crate) fn facing(at: [f32; 3], eye: [f32; 3]) -> f32 {
    let turn = (eye[1] - at[1]).atan2(eye[0] - at[0]).to_degrees();
    // Adding nothing turns -0 to 0.
    ((turn / STEP).round() * STEP).rem_euclid(360.0) + 0.0
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;

    #[test]
    fn a_structure_faces_whoever_puts_it_there() {
        let at = [10.0, 5.0, 0.0];
        assert_eq!(facing(at, [20.0, 5.0, 3.0]), 0.0);
        assert_eq!(facing(at, [10.0, 9.0, 3.0]), 90.0);
        assert_eq!(facing(at, [0.0, 5.2, 3.0]), 180.0);
        assert_eq!(facing(at, [10.4, -5.0, 3.0]), 270.0);
        assert_eq!(facing(at, at), 0.0);
    }

    /// An upright doorway one unit wide, its foot at `at`, facing `out`.
    fn door(name: &str, at: [f32; 3], out: [f32; 3]) -> Joint {
        let side = [-out[1] * 0.5, out[0] * 0.5];
        let corner = |s: f32, up: f32| [at[0] + s * side[0], at[1] + s * side[1], at[2] + up];
        let p = [corner(-1.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.5), corner(-1.0, 1.5)];
        let edges = (0..4).map(|i| [p[i], p[(i + 1) % 4]]).collect();
        Joint { name: name.into(), kind: JointKind::Doorway, at, out, size: [1.0, 1.5], edges }
    }

    #[test]
    fn a_structure_let_go_by_a_doorway_joins_it() {
        let own = [door("doorway-1", [4.0, 0.0, 0.0], [1.0, 0.0, 0.0]), door("doorway-2", [-4.0, 0.0, 0.0], [-1.0, 0.0, 0.0])];
        let tower = [door("doorway-1", [2.0, 0.0, 3.0], [1.0, 0.0, 0.0])];
        let there = [(7, Stand { at: [10.0, 0.0, 0.0], turn: 0.0 }, &tower[..])];
        let found = seam(&own, &there, [12.4, 0.3, 3.8], 0.0).unwrap();
        assert_eq!((found.to, found.opening.as_str(), found.shut), (7, "Doorway 1", true));
        assert_eq!(found.stand, Stand { at: [16.0, 0.0, 3.0], turn: 0.0 }, "of its two ends the one that needs no turn");
        assert_eq!(found.frame, [[12.0, -0.5, 3.0], [12.0, 0.5, 3.0], [12.0, 0.5, 4.5], [12.0, -0.5, 4.5]], "the doorway itself, in the level");
        assert_eq!(seam(&own, &there, [12.4, 0.3, 3.8], 180.0).unwrap().stand.turn, 180.0);
        assert_eq!(seam(&own, &there, [20.0, 0.0, 3.0], 0.0), None, "too far off");
        let joined = [there[0], (8, found.stand, &own[..])];
        assert_eq!(seam(&own, &joined, [12.4, 0.3, 3.8], 0.0), None, "that doorway has its walkway");
        let wide = [Joint { size: [2.0, 1.5], ..own[0].clone() }];
        assert_eq!(seam(&wide, &there, [12.4, 0.3, 3.8], 0.0), None);
    }

    #[test]
    fn with_no_pack_there_is_nothing_and_a_broken_one_says_why() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        assert!(matches!(app.structure_shelf(), Ok(None)));
        let list = data.path().join("packages/disc-structures/structures.h2s");
        std::fs::create_dir_all(list.parent().unwrap()).unwrap();
        std::fs::write(&list, b"no list").unwrap();
        assert!(app.structure_shelf().is_err());
        std::fs::remove_file(&list).unwrap();
        assert!(matches!(app.structure_shelf(), Ok(None)));
    }

    #[test]
    fn a_structure_stands_only_in_a_map_new_map_made() {
        let mut app = App::new();
        let why = app.stand_structure("tower", [0.0; 3]).unwrap_err();
        assert_eq!(why, "Open your Halo 2 disc first");
    }
}
