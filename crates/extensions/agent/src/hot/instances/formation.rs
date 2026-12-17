//! A batch can draw before it participates in the collision world. Only the
//! original producer can commit it, after the renderer has seen its textures.
use super::*;
use std::sync::atomic::AtomicU32;

pub const PAINT_TICKS: u32 = 120;

#[derive(Debug)]
pub struct Preview {
    pub origin: [f32; 2],
    pieces: BTreeMap<String, Instance>,
    ticks: AtomicU32,
    ready: AtomicBool,
    textured: AtomicBool,
}

impl Preview {
    pub fn contains(&self, id: &str) -> bool {
        self.pieces.contains_key(id)
    }

    pub fn pieces(&self) -> impl Iterator<Item = &Instance> {
        self.pieces.values()
    }

    pub fn ticks(&self) -> u32 {
        self.ticks.load(Ordering::Acquire)
    }

    /// The frame contains the requested geometry and all its base pictures.
    pub fn drawn(&self, ticks: u32) {
        self.ready.store(true, Ordering::Release);
        if ticks >= PAINT_TICKS {
            self.textured.store(true, Ordering::Release);
        }
    }
}

/// Read the preview with the corresponding model revision, never as a
/// separate publication. All other readers continue to see the solid set.
pub fn frame() -> (u64, Vec<Instance>, Option<Arc<Preview>>) {
    let set = lock();
    let mut all: Vec<_> = set.iter().cloned().collect();
    if let Some(p) = &set.preview {
        all.extend(p.pieces().cloned());
    }
    (set.rev(), all, set.preview.clone())
}

fn start(set: &mut Set, origin: [f32; 2], batch: Vec<Instance>) -> Result<Arc<Preview>, String> {
    if set.preview.is_some() || batch.is_empty() || set.len() + batch.len() > MAX_INSTANCES {
        return Err("live instance batch unavailable".into());
    }
    let mut pieces = BTreeMap::new();
    for piece in batch {
        if piece.light != "quick"
            || set.get(&piece.id).is_some()
            || pieces.insert(piece.id.clone(), piece).is_some()
        {
            return Err("expected unique quick instances".into());
        }
    }
    let p = Arc::new(Preview {
        origin,
        pieces,
        ticks: AtomicU32::new(0),
        ready: AtomicBool::new(false),
        textured: AtomicBool::new(false),
    });
    set.preview = Some(p.clone());
    set.rev += 1;
    Ok(p)
}

fn current(set: &Set, p: &Arc<Preview>) -> bool {
    set.preview
        .as_ref()
        .is_some_and(|active| Arc::ptr_eq(active, p))
}

fn finish(set: &mut Set, p: &Arc<Preview>) -> Result<(), String> {
    if !current(set, p) || !p.textured.load(Ordering::Acquire) {
        return Err("live preview superseded or undrawn".into());
    }
    if set.len() + p.pieces.len() > MAX_INSTANCES || p.pieces.keys().any(|id| set.get(id).is_some())
    {
        return Err("live preview conflicts with an edit".into());
    }
    set.map.extend(p.pieces.clone());
    set.preview = None;
    set.rev += 1;
    Ok(())
}

pub struct Batch(Arc<Preview>);

impl Batch {
    /// Called by the map's tick owner with already parsed geometry.
    pub fn begin(origin: [f32; 2], batch: Vec<Instance>) -> Result<Self, String> {
        if !consumers().drawn()
            || !sim_collision::hulls::registered()
            || !sim_collision::live_faces::bodies()
        {
            return Err("live drawing and collision required".into());
        }
        start(&mut lock(), origin, batch).map(Self)
    }

    pub fn preview(&self) -> &Preview {
        &self.0
    }

    /// Drive presentation from simulation ticks, including across pauses.
    pub fn advance(&self) -> Result<bool, String> {
        if !current(&lock(), &self.0) {
            return Err("live preview superseded".into());
        }
        if self.0.ready.load(Ordering::Acquire) && self.0.ticks() < PAINT_TICKS {
            self.0.ticks.fetch_add(1, Ordering::Release);
        }
        Ok(self.0.textured.load(Ordering::Acquire))
    }

    /// The host checks occupancy here on the same tick it commits.
    pub fn commit(&self, calls: &crate::sim::calls::Shared) -> Result<(), String> {
        let mut set = lock();
        finish(&mut set, &self.0)?;
        publish_collision(&set);
        drop(set);
        wake_near(
            &Arc::new(Mutex::new(Some(calls.clone()))),
            hull_boxes(self.0.pieces()),
        );
        Ok(())
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let mut set = lock();
        if current(&set, &self.0) {
            set.preview = None;
            set.rev += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn piece() -> Instance {
        Instance {
            id: "piece".into(),
            light: "quick".into(),
            hulls: vec![Hull {
                faces: vec![],
                planes: vec![[0., 0., 1., 0.]],
            }],
        }
    }

    #[test]
    fn only_a_fully_drawn_current_batch_can_publish_collision() {
        let mut s = Set::default();
        let a = start(&mut s, [4., 1.], vec![piece()]).unwrap();
        assert!(collision_hulls(&s).is_empty());
        a.drawn(PAINT_TICKS - 1);
        assert!(finish(&mut s, &a).is_err());
        a.drawn(PAINT_TICKS);
        s.at_epoch(2);
        let b = start(&mut s, [4., 1.], vec![piece()]).unwrap();
        assert!(finish(&mut s, &a).is_err());
        assert!(collision_hulls(&s).is_empty());
        b.drawn(PAINT_TICKS);
        finish(&mut s, &b).unwrap();
        assert_eq!(collision_hulls(&s).len(), 1);
        assert!(finish(&mut s, &b).is_err());
        assert!(start(&mut s, [4., 1.], vec![piece()]).is_err());
    }
}
