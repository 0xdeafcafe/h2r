//! A host-selected batch uses the same keyed light stream as an Incursion
//! passage, starting at its own entrance. The timer belongs to simulation.
use super::*;
use agent::hot::instances::formation::{PAINT_TICKS, Preview};
use std::sync::Weak;

struct Cached {
    owner: Weak<Preview>,
    paint: Paint,
    materials: Vec<String>,
}

fn rows(run: Run, tick: u32) -> Option<([f32; 4], [f32; 4])> {
    if tick >= PAINT_TICKS {
        return None;
    }
    // The entire outline precedes the material. Negative lead keeps even
    // the nearest corner in wire while the pictures are loading.
    let wire = NOISE + 0.25;
    let speed = (run.end() + wire) * 30. / PAINT_TICKS as f32;
    let front = speed * tick as f32 / 30. - wire;
    Some((
        [front, run.span, speed, run.seed],
        [2. * (run.span + wire), run.band, NOISE, 0.],
    ))
}

// Returning a tick acknowledges that exact pose after frame publication.
pub(in super::super) fn frame(
    preview: Option<&Arc<Preview>>,
    running: Option<&str>,
    pieces: &[Piece],
    groups: &mut [InstanceGroup],
) -> Option<u32> {
    static CACHE: Mutex<Option<Cached>> = Mutex::new(None);
    let mut held = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let Some(batch) = preview else {
        *held = None;
        return None;
    };
    if held
        .as_ref()
        .is_none_or(|c| !c.owner.ptr_eq(&Arc::downgrade(batch)))
    {
        let mine: Vec<&Piece> = pieces
            .iter()
            .filter(|p| p.instance.is_some() && batch.contains(p.id))
            .collect();
        if mine.len() != batch.pieces().count() || mine.iter().any(|p| p.vertices.is_empty()) {
            return None;
        }
        let print = fingerprint(&mine);
        let paint = paint(0, batch.origin, print, &mine, groups)?;
        let mut materials = Vec::new();
        for f in batch.pieces().flat_map(|i| &i.hulls).flat_map(|h| &h.faces) {
            if !materials.contains(&f.material) {
                materials.push(f.material.clone());
            }
        }
        *held = Some(Cached {
            owner: Arc::downgrade(batch),
            paint,
            materials,
        });
    }
    let cached = held.as_ref()?;
    let ticks = batch.ticks();
    if let Some(rows) = rows(cached.paint.run, ticks) {
        cached.paint.apply(Some(rows), pieces, groups);
    }
    let images = super::super::IMAGES
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    let running = running?;
    cached
        .materials
        .iter()
        .all(|m| {
            matches!(
                images.slots.get(&(running.to_owned(), m.clone())),
                Some(super::super::Slot::Ready(Some(_)) | super::super::Slot::Panel { .. })
            )
        })
        .then_some(ticks)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_precedes_the_fill_and_the_finished_piece_draws_unmodified() {
        let run = Run::new(12., 73);
        let (r, shape) = rows(run, 0).unwrap();
        assert!(r[0] + shape[2] < 0.);
        assert!(r[0] - r[1] - shape[2] > -shape[0]);
        assert_eq!(shape[3], 0.);
        let (end, _) = rows(run, PAINT_TICKS - 1).unwrap();
        assert!(end[0] > run.span + NOISE + run.band);
        assert!(rows(run, PAINT_TICKS).is_none());
    }
}
