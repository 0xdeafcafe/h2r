//! Prepare a staged terrain section without borrowing the guest or blocking a tick.
//! The stage remains the caller's until a checked swap consumes it.
use super::*;
use sim_collision::patches::{self as terrain, Section};
use std::sync::{OnceLock, mpsc};

type Scenery = (
    u64,
    Vec<instances::Instance>,
    Option<Arc<instances::formation::Preview>>,
);
type Ground = (u64, u64, Vec<patches::Patch>);

/// Lock in publication order. A frame cannot combine the old gate with a
/// newly arrived road, or lose an in-progress instance preview.
pub fn snapshot() -> (u64, Scenery, Ground) {
    let terrain = patches::lock();
    let scenery = instances::formation::frame();
    let epoch = REPORT.lock().unwrap_or_else(|e| e.into_inner()).epoch;
    (
        epoch,
        scenery,
        (
            terrain.mesh_rev(),
            terrain.state_rev(),
            terrain.iter().cloned().collect(),
        ),
    )
}

#[derive(Clone, Copy)]
struct Frame {
    mesh_rev: u64,
    sections: usize,
    gpu_revision: Option<u64>,
}

#[derive(Clone, Copy, Default)]
struct Report {
    epoch: u64,
    frame: Option<Frame>,
}

impl Report {
    fn reset(&mut self, epoch: u64) {
        if self.epoch != epoch {
            self.epoch = epoch;
            self.frame = None;
        }
    }

    fn record(&mut self, epoch: u64, frame: Frame) -> bool {
        if self.epoch != epoch {
            return false;
        }
        self.frame = Some(frame);
        true
    }

    fn status(self, epoch: u64, mesh_rev: u64, read: impl FnOnce() -> Value) -> (Value, Value) {
        let Some(frame) = self.frame.filter(|_| self.epoch == epoch) else {
            return (Value::Null, Value::Null);
        };
        // The world pass may still be encoding an older frame or waiting
        // for its first view. A texture change also changes GPU revision.
        let gpu = frame.gpu_revision
            .filter(|_| frame.mesh_rev == mesh_rev)
            .and_then(|expected| {
                let gpu = read();
                (gpu["revision"].as_u64() == Some(expected)).then_some(gpu)
            })
            .unwrap_or(Value::Null);
        (json!({"mesh_rev":frame.mesh_rev, "sections":frame.sections}), gpu)
    }
}

static REPORT: Mutex<Report> = Mutex::new(Report { epoch: 0, frame: None });
static RENDER_STATS: OnceLock<fn() -> Value> = OnceLock::new();

pub(super) fn at_epoch(epoch: u64) {
    REPORT.lock().unwrap_or_else(|e| e.into_inner()).reset(epoch);
}

pub fn set_render_stats(read: fn() -> Value) {
    let _ = RENDER_STATS.set(read);
}

/// Refuse a late frame assembled for a map that has already gone away.
pub fn drawn(epoch: u64, mesh_rev: u64, sections: usize, gpu_revision: Option<u64>) -> bool {
    REPORT.lock().unwrap_or_else(|e| e.into_inner())
        .record(epoch, Frame { mesh_rev, sections, gpu_revision })
}

fn inventory(set: &patches::Set, collision: Option<&terrain::Set>, id: Option<&str>) -> Value {
    let sections = set
        .iter()
        .filter(|p| id.is_none_or(|id| id == p.id))
        .map(|p| {
            let mut row =
                json!({"id": p.id, "at": p.grid.at, "solid": p.solid, "reveal": p.reveal});
            if let Some(installed) = collision
                && let Some(slot) = installed.slot_at(p.grid.at)
                && installed
                    .grid(slot)
                    .is_some_and(|grid| Arc::ptr_eq(grid, &p.grid))
                && let Some(section) = installed.section(slot)
            {
                row["bsp"] = json!({
                    "slot": slot, "generation": installed.generation(slot),
                    "nodes": section.node_count(), "leaves": section.leaves().len(),
                    "triangles": section.triangles().len(), "bounds": section.bounds(),
                });
            }
            row
        })
        .collect::<Vec<_>>();
    json!({"mesh_rev":set.mesh_rev(), "state_rev":set.state_rev(), "sections":sections})
}

pub(super) fn status(p: Value, ctx: &mut crate::GameCtx<'_>) -> Result<Value, RpcError> {
    let params = super::super::object(&p)?;
    let id = params
        .get("id")
        .map(|v| v.as_str().ok_or_else(|| invalid("id: a section name")))
        .transpose()?;
    let (mut reply, report, mesh_rev) = {
        let ground = patches::lock();
        let objects = instances::lock();
        let mut result = inventory(&ground, terrain::current().as_deref(), id);
        result["instance_rev"] = json!(objects.rev());
        result["joins"] = json!(navigation::joins(ctx.map_epoch));
        let report = *REPORT.lock().unwrap_or_else(|e| e.into_inner());
        (result, report, ground.mesh_rev())
    };
    reply["epoch"] = json!(ctx.epoch);
    let (frame, gpu) = report.status(ctx.map_epoch, mesh_rev, || {
        RENDER_STATS.get().map_or(Value::Null, |read| read())
    });
    reply["frame"] = frame;
    reply["gpu"] = gpu;
    Ok(reply)
}

pub(super) struct Candidate {
    pub changes: Changes,
    // Pin the exact compiled sections until both the checked walks and the
    // published collision set have acquired them.
    pub sections: Vec<Arc<Section>>,
}

fn prepare(bytes: &[u8], id: u64) -> Result<Candidate, RpcError> {
    let changes = staged_wire(bytes, id)?.check().map_err(invalid)?;
    let sections = changes.patches.iter().map(|p| p.grid.section()).collect();
    Ok(Candidate { changes, sections })
}

pub(super) struct Upload {
    id: u64,
    bytes: Arc<Vec<u8>>,
    epoch: u64,
    map_epoch: u64,
    revisions: (u64, u64),
}

fn revisions() -> (u64, u64) {
    let terrain = patches::lock();
    (terrain.state_rev(), instances::lock().rev())
}

impl Upload {
    pub fn capture(stages: &Stages, id: u64, ctx: &crate::GameCtx<'_>) -> Result<Self, RpcError> {
        stages.bytes(ctx.conn, id)?;
        Ok(Self {
            id,
            bytes: Arc::clone(&stages.bufs[&id].1),
            epoch: ctx.epoch,
            map_epoch: ctx.map_epoch,
            revisions: revisions(),
        })
    }

    pub fn check(&self, stages: &Stages, ctx: &crate::GameCtx<'_>) -> Result<(), RpcError> {
        if self.epoch != ctx.epoch
            || self.map_epoch != ctx.map_epoch
            || self.revisions != revisions()
            || !self.matches(stages, ctx.conn)
        {
            return Err(RpcError::new(
                code::MISMATCH,
                "world.region.set: map, region or stage changed during preparation",
            ));
        }
        Ok(())
    }

    fn matches(&self, stages: &Stages, conn: ConnId) -> bool {
        stages
            .bufs
            .get(&self.id)
            .is_some_and(|(owner, bytes)| *owner == conn && Arc::ptr_eq(&self.bytes, bytes))
    }

    pub fn dispatch(
        &self,
        busy: &Arc<()>,
    ) -> Result<mpsc::Receiver<Result<Candidate, RpcError>>, RpcError> {
        // The game executor serializes dispatch. A disconnected worker
        // still holds its permit until it has actually stopped.
        if Arc::strong_count(busy) != 1 {
            return Err(RpcError::new(
                code::UNAVAILABLE,
                "another region is preparing",
            ));
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let id = self.id;
        let bytes = Arc::clone(&self.bytes);
        let gate = Arc::clone(busy);
        std::thread::Builder::new()
            .name("incursion-bsp".into())
            .spawn(move || {
                let result = prepare(&bytes, id);
                drop(gate);
                let _ = tx.send(result);
            })
            .map_err(|e| RpcError::new(code::UNAVAILABLE, format!("section worker: {e}")))?;
        Ok(rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrain::{Set, height, segment};

    #[test]
    fn reset_rejects_late_frames_and_gpu_counts_from_another_revision() {
        let mut report = Report::default();
        let old = Frame { mesh_rev: 9, sections: 2, gpu_revision: Some(51) };
        let previous = || json!({"revision":51, "resident":2});
        report.reset(4);
        assert!(report.record(4, old));
        report.reset(4);
        assert_eq!(report.status(4, 9, previous).1, previous());
        report.reset(5);
        assert!(!report.record(4, old));
        assert_eq!(report.status(5, 9, previous), (Value::Null, Value::Null));
        let new = Frame { gpu_revision: Some(52), ..old };
        assert!(report.record(5, new));
        assert!(report.status(5, 9, previous).1.is_null());
        let current = || json!({"revision":52, "resident":2});
        assert_eq!(report.status(5, 9, current).1, current());
        assert!(report.status(5, 10, current).1.is_null());
        assert!(report.record(5, Frame { mesh_rev: 10, sections: 0, gpu_revision: None }));
        assert!(report.status(5, 10, current).1.is_null());
    }

    fn patch(index: usize, flat: i32) -> Value {
        json!({"id":format!("live.{index}.ground.{index}.0"), "at":[index,0], "flat":flat})
    }

    fn upload(p: Value) -> Candidate {
        let bytes = serde_json::to_vec(&p).unwrap();
        prepare(&bytes, 1).unwrap()
    }

    #[test]
    fn stream_two_sections_repaint_then_cut_and_retire_one() {
        let mut ground = patches::Set::default();
        let mut objects = instances::Set::default();
        let mut collision = Set::new();
        let mut first = None;
        let mut original_generation = None;
        let mut cut = patch(1, 4);
        let mut holes = [0; 512];
        holes[32 * 8 + 4] = 1;
        cut["holes"] = json!(agent_proto::hot::encode_base64(&holes));
        let mut repaint = patch(1, 4);
        repaint["materials"] = json!(["starter/earth"]);
        for (i, p) in [patch(0, 4), patch(1, 4), repaint, cut]
            .into_iter()
            .enumerate()
        {
            let staged = upload(json!({"patches":[p]}));
            staged.changes.apply(7, &mut ground, &mut objects).unwrap();
            collision = collision.with(&patches::collision_grids(&ground));
            let left = collision.slot_at([0, 0]).unwrap();
            let pinned = first.get_or_insert_with(|| staged.sections[0].clone());
            assert!(Arc::ptr_eq(pinned, collision.section(left).unwrap()));
            if i == 0 {
                continue;
            }
            let right = collision.slot_at([1, 0]).unwrap();
            let old = *original_generation.get_or_insert(collision.generation(right));
            assert_eq!(collision.generation(right) != old, i == 3);
            // Bidirectional ray casts and support on each side of the join.
            for (x, dx) in [(31., 4.), (33., -4.)] {
                assert!(segment(&collision, [x, 4., 7.], [dx, 0., -4.], 1.).is_some());
                assert!(height(&collision, x, 4.).is_some());
            }
            // Editor samples retain a hole flag. Only the collision ray
            // should pass through the missing triangles.
            assert_eq!(height(&collision, 48.25, 16.25).unwrap().hole, i == 3);
            assert_eq!(
                segment(&collision, [48.25, 16.25, 5.], [0., 0., -2.], 1.).is_none(),
                i == 3
            );
            let report = inventory(&ground, Some(&collision), Some("live.1.ground.1.0"));
            assert_eq!(
                report["sections"][0]["bsp"]["triangles"],
                if i == 3 { 8190 } else { 8192 }
            );
        }
        upload(json!({"remove_patches":["live.1.ground.1.0"]}))
            .changes
            .apply(7, &mut ground, &mut objects)
            .unwrap();
        let remaining = collision.with(&patches::collision_grids(&ground));
        assert!(height(&remaining, 33., 4.).is_none());
        assert!(height(&remaining, 31., 4.).is_some());
        // A frame that holds the old generation retains that geometry.
        assert!(height(&collision, 33., 4.).is_some());
    }

    #[test]
    fn cracked_edge_or_failed_walk_cannot_displace_the_road() {
        let mut ground = patches::Set::default();
        let mut objects = instances::Set::default();
        upload(json!({"patches":[patch(0,4)]}))
            .changes
            .apply(7, &mut ground, &mut objects)
            .unwrap();
        let before = ground.mesh_rev();
        let crack =
            upload(json!({"patches":[patch(1,5)]}))
                .changes
                .apply(7, &mut ground, &mut objects);
        assert!(crack.unwrap_err().contains("open terrain seam"));
        let failed = upload(json!({"patches":[patch(1,4)]}))
            .changes
            .apply_checked(7, &mut ground, &mut objects, |_, _| {
                Err::<(), _>("bad walk".into())
            });
        assert!(failed.is_err());
        assert_eq!(ground.mesh_rev(), before);
        assert_eq!(ground.len(), 1);
    }

    #[test]
    fn worker_owns_a_snapshot_and_an_append_invalidates_it() {
        let mut stages = Stages::default();
        let id = stages
            .put(
                1,
                None,
                serde_json::to_vec(&json!({"patches":[patch(0,4)]})).unwrap(),
            )
            .unwrap()["stage"]
            .as_u64()
            .unwrap();
        let upload = Upload {
            id,
            bytes: stages.bufs[&id].1.clone(),
            epoch: 1,
            map_epoch: 1,
            revisions: (0, 0),
        };
        assert!(upload.matches(&stages, 1));
        assert!(!upload.matches(&stages, 2));
        let worker = Arc::new(());
        let rx = upload.dispatch(&worker).unwrap();
        stages.put(1, Some(id), b"invalid".to_vec()).unwrap();
        assert!(!upload.matches(&stages, 1));
        let ready = rx.recv().unwrap().unwrap();
        assert_eq!(ready.sections[0].triangles().len(), 8192);
        assert!(prepare(stages.bytes(1, id).unwrap(), id).is_err());
    }
}
