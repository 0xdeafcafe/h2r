//! Ready-made structures that stand in the level
//! (docs/apps/studio/structure-pack.md, "Moved by hand"). They are no part
//! of the scenario: whoever keeps them hands the session where each stands
//! ([`Session::stand`]), one is selected, moved and turned as a placement
//! is, and the holder reads the new place back when the gesture ends.
use super::*;

/// A structure and where it stands.
#[derive(Clone, Debug, PartialEq)]
pub struct Stood {
    /// Its number in the level.
    pub id: u32,
    pub name: String,
    pub position: Vec3,
    /// Radians from +x towards +y.
    pub yaw: f32,
    /// Its bounds and its faces about its own middle; empty when the
    /// player's pack does not have it.
    pub bounds: Bounds,
    pub faces: Arc<Vec<[Vec3; 3]>>,
}

impl Stood {
    /// A direction of its own, in the level.
    pub fn vector(&self, [x, y, z]: Vec3) -> Vec3 {
        let (s, c) = self.yaw.sin_cos();
        [c * x - s * y, s * x + c * y, z]
    }

    /// A place of its own, in the level.
    pub fn point(&self, p: Vec3) -> Vec3 {
        geometry::add(self.vector(p), self.position)
    }

    /// The corners of its box in the level: bit 0 is x, bit 1 y, bit 2 z.
    pub fn corners(&self) -> [Vec3; 8] {
        let Bounds { min, max } = self.bounds;
        std::array::from_fn(|i| {
            self.point(std::array::from_fn(|k| {
                if i >> k & 1 == 0 { min[k] } else { max[k] }
            }))
        })
    }

    /// How far along `ray` its nearest face is.
    fn hit(&self, ray: &Ray) -> Option<f32> {
        let (s, c) = self.yaw.sin_cos();
        let back = |[x, y, z]: Vec3| [c * x + s * y, c * y - s * x, z];
        let own = Ray {
            origin: back(geometry::sub(ray.origin, self.position)),
            dir: back(ray.dir),
        };
        if !crosses(&self.bounds, &own) {
            return None;
        }
        self.faces
            .iter()
            .filter_map(|t| own.triangle(t))
            .min_by(f32::total_cmp)
    }
}

/// Whether `ray` goes through the box.
fn crosses(bounds: &Bounds, ray: &Ray) -> bool {
    let (mut from, mut to) = (0.0f32, f32::INFINITY);
    for k in 0..3 {
        let ends = [bounds.min[k], bounds.max[k]].map(|b| (b - ray.origin[k]) * ray.dir[k].recip());
        // A ray in the plane of a side gives no number, which min and max
        // leave out.
        from = from.max(ends[0].min(ends[1]) - 1e-3);
        to = to.min(ends[0].max(ends[1]) + 1e-3);
    }
    from <= to
}

impl Session {
    /// The structures that stand in the level from here on. One selected
    /// stays so while it is among them.
    pub fn stand(&mut self, stood: Vec<Stood>) {
        self.stood = stood;
        if self.selected_stood().is_none() {
            self.stood_selected = None;
        }
        let there = |id: &u32| self.stood.iter().any(|s| s.id == *id);
        self.stood_also.retain(there);
    }

    pub fn stood(&self) -> &[Stood] {
        &self.stood
    }

    /// The one that is selected.
    pub fn selected_stood(&self) -> Option<&Stood> {
        // A new entry is selected with no word to this one.
        let id = self.stood_selected.filter(|_| self.selected.is_none())?;
        self.stood.iter().find(|s| s.id == id)
    }

    /// Every one that is selected, the last one picked first.
    pub fn selected_stoods(&self) -> impl Iterator<Item = &Stood> {
        let last = self.selected_stood();
        let also = self.stood_also.iter().filter(move |_| last.is_some());
        let also = also.filter_map(|id| self.stood.iter().find(|s| s.id == *id));
        last.into_iter().chain(also)
    }

    /// Whether structure `id` is among those selected.
    pub fn is_stood_selected(&self, id: u32) -> bool {
        self.selected_stoods().any(|s| s.id == id)
    }

    /// Selects a structure beside those that are, or lets it go.
    pub fn toggle_stood(&mut self, id: u32) {
        let mut all: Vec<u32> = self.selected_stoods().map(|s| s.id).collect();
        match all.iter().position(|had| *had == id) {
            Some(at) => drop(all.remove(at)),
            None => all.insert(0, id),
        }
        self.select_stoods(&all);
    }

    /// Selects structures, the last one picked first, and nothing else.
    pub fn select_stoods(&mut self, ids: &[u32]) {
        self.select_stood(ids.first().copied());
        let there = |id: &&u32| self.stood.iter().any(|s| s.id == **id);
        self.stood_also = ids.iter().skip(1).filter(there).copied().collect();
    }

    /// Select a structure, clearing everything else, or none.
    pub fn select_stood(&mut self, id: Option<u32>) {
        self.select(None);
        self.stood_also.clear();
        self.stood_selected = id.filter(|id| self.stood.iter().any(|s| s.id == *id));
    }

    /// The nearest structure along `ray` that is none of `but`, and how far
    /// along it is.
    pub fn stood_hit(&self, ray: &Ray, but: &[u32]) -> Option<(f32, u32)> {
        self.stood
            .iter()
            .filter(|s| !but.contains(&s.id))
            .filter_map(|s| Some((s.hit(ray)?, s.id)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// [`Self::gesture_set`] on the selected structure: it moves, and turns
    /// about its upright. The others that are selected keep their place to it.
    pub(super) fn move_stood(&mut self, position: Vec3, yaw: f32) {
        let Some((from, was)) = self.selected_stood().map(|s| (s.position, s.yaw)) else {
            return;
        };
        let is_place = position.iter().chain([&yaw]).all(|x| x.is_finite());
        if !is_place || (from, was) == (position, yaw) {
            return;
        }
        let ids: Vec<u32> = self.selected_stoods().map(|s| s.id).collect();
        let (sin, cos) = (yaw - was).sin_cos();
        for s in self.stood.iter_mut().filter(|s| ids.contains(&s.id)) {
            if s.id == ids[0] {
                (s.position, s.yaw) = (position, yaw);
                continue;
            }
            let [x, y, z] = geometry::sub(s.position, from);
            let turned = [cos * x - sin * y, sin * x + cos * y, z];
            s.position = geometry::add(position, turned);
            if yaw != was {
                s.yaw += yaw - was;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wall one unit before the middle, two wide and three high.
    fn wall(id: u32, position: Vec3, yaw: f32) -> Stood {
        let [a, b, c, d] = [
            [1.0, -1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, 3.0],
            [1.0, -1.0, 3.0],
        ];
        let mut bounds = Bounds::EMPTY;
        [a, b, c, d].into_iter().for_each(|p| bounds.add(p));
        Stood {
            id,
            name: "Wall".into(),
            position,
            yaw,
            bounds,
            faces: Arc::new(vec![[a, b, c], [a, c, d]]),
        }
    }

    const EAST: f32 = 0.0;
    const NORTH: f32 = std::f32::consts::FRAC_PI_2;

    #[test]
    fn a_ray_meets_the_structure_where_it_stands() {
        let mut s = Session::new();
        s.stand(vec![
            wall(1, [10.0, 0.0, 0.0], EAST),
            wall(2, [30.0, 0.0, 0.0], EAST),
        ]);
        let ray = Ray {
            origin: [0.0, 0.5, 1.0],
            dir: [1.0, 0.0, 0.0],
        };
        let (t, id) = s.stood_hit(&ray, &[]).unwrap();
        assert_eq!((t.round(), id), (11.0, 1), "the nearer one");
        assert_eq!(
            s.stood_hit(&ray, &[1]).map(|(_, id)| id),
            Some(2),
            "the one behind it"
        );
        let over = Ray {
            origin: [0.0, 0.5, 4.0],
            ..ray
        };
        assert_eq!(s.stood_hit(&over, &[]), None);
        // Turned a quarter it is a unit further on along +y.
        s.stand(vec![wall(1, [0.0, 10.0, 0.0], NORTH)]);
        let north = Ray {
            origin: [0.5, 0.0, 1.0],
            dir: [0.0, 1.0, 0.0],
        };
        assert_eq!(s.stood_hit(&north, &[]).map(|(t, _)| t.round()), Some(11.0));
        let corner = s.stood()[0].corners()[0];
        assert!(
            (corner[0] - 1.0).abs() < 1e-4 && (corner[1] - 11.0).abs() < 1e-4,
            "{corner:?}"
        );
    }

    #[test]
    fn it_is_selected_alone_and_moved_and_turned_as_a_placement_is() {
        let mut s = Session::new();
        s.stand(vec![wall(1, [10.0, 0.0, 0.0], EAST)]);
        s.select_stood(Some(4));
        assert!(s.selected_stood().is_none(), "there is no such structure");
        s.select_stood(Some(1));
        let t = s.selected_transform().unwrap();
        assert_eq!(
            (t.position, t.rotation),
            ([10.0, 0.0, 0.0], Some(RotationField::Facing(EAST)))
        );
        assert!(s.selected().is_none() && s.selected_volume().is_none());
        let (middle, radius) = s.selection_sphere().unwrap();
        assert_eq!(middle, [11.0, 0.0, 1.5]);
        assert!(radius > 1.0);

        s.gesture_set([12.0, 3.0, 1.0], [NORTH, 0.0, 0.0]).unwrap();
        assert!(s.in_gesture());
        s.end_gesture();
        assert!(
            !s.in_gesture() && !s.is_dirty(),
            "the scenario has no such edit"
        );
        let now = s.selected_stood().unwrap();
        assert_eq!((now.position, now.yaw), ([12.0, 3.0, 1.0], NORTH));

        // The list is given again after a build: it stays selected while it
        // is there.
        s.stand(vec![
            wall(1, [12.0, 3.0, 1.0], NORTH),
            wall(2, [0.0; 3], EAST),
        ]);
        assert_eq!(s.selected_stood().map(|s| s.id), Some(1));
        s.stand(vec![wall(2, [0.0; 3], EAST)]);
        assert!(s.selected_stood().is_none() && s.selected_transform().is_none());
        s.select_stood(Some(2));
        s.select(None);
        assert!(
            s.selected_stood().is_none(),
            "a click on nothing lets it go"
        );
    }

    #[test]
    fn several_are_picked_and_keep_their_places_to_each_other() {
        let mut s = Session::new();
        let there = vec![
            wall(1, [0.0; 3], EAST),
            wall(2, [10.0, 0.0, 0.0], EAST),
            wall(3, [20.0, 0.0, 0.0], EAST),
        ];
        s.stand(there.clone());
        let ids = |s: &Session| s.selected_stoods().map(|s| s.id).collect::<Vec<_>>();
        s.toggle_stood(1);
        s.toggle_stood(2);
        assert_eq!(ids(&s), [2, 1], "the last one picked is first");
        s.gesture_set([10.0, 5.0, 0.0], [NORTH, 0.0, 0.0]).unwrap();
        s.end_gesture();
        let one = &s.stood()[0];
        assert!((one.position[0] - 10.0).abs() < 1e-3, "{:?}", one.position);
        assert!((one.position[1] + 5.0).abs() < 1e-3, "{:?}", one.position);
        assert_eq!((one.yaw, s.stood()[2].position), (NORTH, [20.0, 0.0, 0.0]));

        s.toggle_stood(2);
        assert_eq!(ids(&s), [1]);
        s.toggle_stood(3);
        s.stand(there[..1].to_vec());
        assert!(ids(&s).is_empty(), "the last one picked is gone");
        s.select_stoods(&[1, 9]);
        assert_eq!(ids(&s), [1]);
        s.select(None);
        assert!(ids(&s).is_empty());
    }

    #[test]
    fn one_the_pack_does_not_have_is_moved_and_not_picked() {
        let mut s = Session::new();
        let bare = Stood {
            bounds: Bounds::EMPTY,
            faces: Arc::default(),
            ..wall(1, [5.0, 0.0, 0.0], EAST)
        };
        s.stand(vec![bare]);
        let ray = Ray {
            origin: [0.0; 3],
            dir: [1.0, 0.0, 0.0],
        };
        assert_eq!(s.stood_hit(&ray, &[]), None);
        s.select_stood(Some(1));
        assert_eq!(s.selection_sphere().map(|(c, _)| c), Some([5.0, 0.0, 0.0]));
        assert!(s.selected_transform().is_some());
    }
}
