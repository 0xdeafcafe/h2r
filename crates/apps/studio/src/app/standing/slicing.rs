//! The things of the open map cut along a plane, each into two that stand
//! where it stood (docs/apps/studio/whole-levels.md, "Slicing").

use starter_map::placed::Plane;

use super::*;

/// What a slice made.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Sliced {
    /// The part in front of the plane, which keeps its number, and the one
    /// behind.
    pub parts: Vec<[u32; 2]>,
    /// Those the plane does not meet, which are as they were.
    pub missed: Vec<u32>,
}

impl App {
    /// Why numbers `ids` cannot be sliced now, if they cannot.
    pub(crate) fn slice_off(&self, ids: &[u32]) -> Option<String> {
        if let Some(why) = self.structures_shut() {
            return Some(why.to_owned());
        }
        if ids.is_empty() {
            return Some("Select what to slice first".into());
        }
        let is_read = |id: &u32| self.standing.get(*id).is_some_and(|p| self.standing.shape(&p.key).is_some());
        let unread = ids.iter().find(|id| !is_read(id))?;
        Some(self.structure_name(*unread).map_or_else(|gone| gone, |name| format!("{name} is not read yet")))
    }

    /// Cuts each of `ids` that `plane` meets into two: one undo step for all.
    /// A call that `waits` lets their shapes be read first.
    pub(crate) fn slice_structures(&mut self, ids: &[u32], plane: &Plane, waits: bool) -> Result<Sliced, String> {
        self.follow_structures();
        #[cfg(feature = "native")]
        if waits {
            self.shapes_are_read(ids)?;
        }
        #[cfg(not(feature = "native"))]
        let _ = waits;
        if let Some(why) = self.slice_off(ids) {
            return Err(why);
        }
        let faces = |id: u32| {
            let shape = self.standing.get(id).and_then(|p| self.standing.shape(&p.key));
            shape.map(|s| s.faces.clone()).unwrap_or_default()
        };
        let mut each = ids.to_vec();
        each.sort_unstable();
        each.dedup();
        let faces: Vec<(u32, Arc<Vec<[Vec3; 3]>>)> = each.iter().map(|id| (*id, faces(*id))).collect();
        let label = match each.as_slice() {
            [one] => format!("slice {}", self.structure_name(*one)?),
            many => format!("slice {} things", many.len()),
        };
        let sliced = self.change_structures(label.clone(), |all| {
            let mut out = Sliced::default();
            for (id, faces) in &faces {
                match all.slice(*id, plane, faces)? {
                    Some(behind) => out.parts.push([*id, behind]),
                    None => out.missed.push(*id),
                }
            }
            if out.parts.is_empty() {
                return Err("The cut does not go through it: move it, or turn it".into());
            }
            Ok(out)
        })?;
        self.pick_structure(sliced.parts.first().map(|[front, _]| *front));
        self.info(format!("{label}: {}", self.stage().words()));
        Ok(sliced)
    }

    /// How many triangles of number `id` are in front of `plane` and how many
    /// behind. One that is on both sides counts for both.
    pub(crate) fn slice_sides(&self, id: u32, plane: &Plane) -> Option<[usize; 2]> {
        let p = self.standing.get(id)?;
        let shape = self.standing.shape_of(p)?;
        Some(plane.sides(&p.stand(), &shape.faces))
    }

    /// Waits until all of each of `ids` is read, and what is left of it.
    #[cfg(feature = "native")]
    pub(crate) fn shapes_are_read(&mut self, ids: &[u32]) -> Result<(), String> {
        self.read_shapes();
        let mut wanted: Vec<(u32, String)> = Vec::new();
        for id in ids {
            let p = self.standing.get(*id).ok_or_else(|| gone(*id))?;
            wanted.extend([(*id, p.key.clone()), (*id, p.shape())]);
        }
        for (id, key) in wanted {
            // A part is asked for once all of it is in.
            self.read_shapes();
            if let Some(Reading::Coming(rx)) = self.standing.shapes.get(&key) {
                let answer = rx.recv().unwrap_or_else(|_| Err("its reader stopped".into()));
                self.shape_answered(key.clone(), answer);
            }
            if self.standing.shape(&key).is_none() {
                let why = self.standing.unread.get(&key).map_or("it is not in the pack", String::as_str);
                return Err(format!("{}: {why}", self.structure_name(id)?));
            }
        }
        Ok(())
    }
}
