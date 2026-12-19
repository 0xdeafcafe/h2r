//! One tick-boundary swap of Incursion terrain and built geometry. Parse
//! staged bytes before taking either world lock. Only the game thread
//! publishes collision, so no simulation step sees half a region.

mod navigation;
mod stream;
mod support;
pub use navigation::{Beach, Join, Walk, joins, walk};
pub use pathfind::incursion::{
    BEACHES, CAMPS, CROSSING_POST, FLIGHTS, FORMATIONS, LANDING_GUARDS, MAX_DEFENDERS, OFFSETS,
    OPENING_SLOT, PATROLS, RAMP_START, STORES_OFFSETS, beach_index, beach_posts, camp_index,
    camp_posts, checked_posts, defender_surface, defenders, environment, formation, profile, ramp_point,
};
pub use stream::{drawn, set_render_stats, snapshot};

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use agent_proto::hot::method;
use agent_proto::sim::{SessionKind, SessionView};
use agent_proto::{Boundary, RpcError, code};
use runtime::Guest;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Stages, WithGuest, instances, invalid, patches, permit, with};
use crate::{Access, Agent, ConnId};

/// Map changes, checkpoint restores and rewinds take the same two locks
/// in the same order as commit and the renderer's region snapshot.
pub(crate) fn at_epoch(epoch: u64) {
    let mut terrain = patches::lock();
    let mut objects = instances::lock();
    patches::at_epoch_locked(&mut terrain, epoch);
    instances::at_epoch_locked(&mut objects, epoch);
    stream::at_epoch(epoch);
}

/// The authored scenario, including the path form from a map load.
pub fn is_incursion(map: Option<&str>) -> bool {
    let name = map
        .unwrap_or_default()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    name.eq_ignore_ascii_case("incursion") || name.eq_ignore_ascii_case("incursion.map")
}

/// A host can have phantom peers without a second human. Count them
/// only after checking the live membership, including unseated peers.
pub fn solo(g: &dyn guest_layout::GuestMemory, session: &SessionView) -> bool {
    use bots::phantom::session::{host_session, solo_host};
    match session.kind {
        SessionKind::Local => session.peers.is_none_or(|n| n <= 1),
        SessionKind::MpHost => {
            session.peers.is_some()
                && host_session(g).is_ok_and(|s| solo_host(g, s).unwrap_or(false))
        }
        _ => false,
    }
}

fn authorize(
    p: &Value,
    epoch: u64,
    map: Option<&str>,
    boundary: Boundary,
    session: SessionView,
    external: bool,
) -> Result<(), RpcError> {
    if p.get("epoch").and_then(Value::as_u64).is_none() {
        return Err(invalid("epoch: the current edit.map epoch is required"));
    }
    let local = !external
        && match session.kind {
            SessionKind::Local => session.peers.is_none_or(|n| n <= 1),
            SessionKind::MpHost => session.peers == Some(1),
            _ => false,
        };
    permit(session, p, epoch)?;
    if !local || !is_incursion(map) {
        return Err(RpcError::new(
            code::INVALID_REQUEST,
            "world.region.set requires a local Incursion game",
        ));
    }
    if boundary != Boundary::Tick {
        return Err(RpcError::new(
            code::UNAVAILABLE,
            "world.region.set requires a tick boundary",
        ));
    }
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Wire {
    #[serde(deserialize_with = "requested_walk")]
    walk: Option<navigation::Request>,
    patches: Vec<Value>,
    instances: Vec<Value>,
    remove_patches: Vec<String>,
    remove_instances: Vec<String>,
}

// Absent is ordinary traversal. An explicit null or partial request
// must never silently downgrade a native transaction.
fn requested_walk<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<navigation::Request>, D::Error> {
    navigation::Request::deserialize(d).map(Some)
}

fn staged_wire(bytes: &[u8], id: u64) -> Result<Wire, RpcError> {
    if !bytes.trim_ascii_start().starts_with(b"{") {
        return Err(invalid(format!("stage {id}: expected a region object")));
    }
    serde_json::from_slice(bytes).map_err(|e| invalid(format!("stage {id}: {e}")))
}

fn stage_id(p: &Value) -> Result<Option<u64>, RpcError> {
    let fields = p.as_object().ok_or_else(|| invalid("expected an object"))?;
    let Some(stage) = fields.get("stage") else {
        return Ok(None);
    };
    if fields.keys().any(|k| k != "stage" && k != "epoch") {
        return Err(invalid("stage takes the place of all four region arrays"));
    }
    stage
        .as_u64()
        .map(Some)
        .ok_or_else(|| invalid("stage: a stage id"))
}

fn inline(mut p: Value) -> Result<Changes, RpcError> {
    let fields = p
        .as_object_mut()
        .ok_or_else(|| invalid("expected an object"))?;
    fields.remove("epoch");
    serde_json::from_value::<Wire>(p)
        .map_err(|e| invalid(e.to_string()))?
        .check()
        .map_err(invalid)
}

struct Changes {
    walk: Option<navigation::Request>,
    patches: Vec<patches::Patch>,
    instances: Vec<instances::Instance>,
    remove_patches: Vec<String>,
    remove_instances: Vec<String>,
}

impl Wire {
    fn check(self) -> Result<Changes, String> {
        for (name, count, ids, max) in [
            (
                "patches",
                self.patches.len(),
                &self.remove_patches,
                patches::MAX_PATCHES,
            ),
            (
                "instances",
                self.instances.len(),
                &self.remove_instances,
                instances::MAX_INSTANCES,
            ),
        ] {
            if count > max || ids.len() > max {
                return Err(format!(
                    "{name} and remove_{name} take at most {max} entries each"
                ));
            }
            for (i, id) in ids.iter().enumerate() {
                if id.is_empty()
                    || id.len() > instances::MAX_ID
                    || !id.bytes().all(|c| c.is_ascii_graphic())
                {
                    return Err(format!("remove_{name}[{i}]: invalid id"));
                }
            }
        }
        let patches = self
            .patches
            .iter()
            .enumerate()
            .map(|(i, p)| patches::parse(p, &format!("patches[{i}]")))
            .collect::<Result<_, _>>()?;
        let mut ids = HashSet::new();
        let mut instances = Vec::new();
        for (i, v) in self.instances.iter().enumerate() {
            let instance = instances::parse(v, &format!("instances[{i}]"))?;
            if !ids.insert(instance.id.clone()) {
                return Err(format!("instances[{i}]: duplicate id {:?}", instance.id));
            }
            instances.push(instance);
        }
        Ok(Changes {
            walk: self.walk,
            patches,
            instances,
            remove_patches: self.remove_patches,
            remove_instances: self.remove_instances,
        })
    }
}

type Aabb = ([f32; 3], [f32; 3]);

impl Changes {
    #[cfg(test)]
    fn apply(
        self,
        epoch: u64,
        terrain: &mut patches::Set,
        objects: &mut instances::Set,
    ) -> Result<(Value, Vec<Aabb>), String> {
        self.apply_checked(epoch, terrain, objects, |_, _| Ok(()))
            .map(|(r, m, _)| (r, m))
    }

    fn apply_checked<T>(
        self,
        epoch: u64,
        terrain: &mut patches::Set,
        objects: &mut instances::Set,
        check: impl FnOnce(&patches::Set, &instances::Set) -> Result<T, String>,
    ) -> Result<(Value, Vec<Aabb>, T), String> {
        let (mut ground, mut built) = (terrain.clone(), objects.clone());
        ground.at_epoch(epoch);
        built.at_epoch(epoch);
        let removed_patches = self
            .remove_patches
            .iter()
            .filter(|id| ground.remove(id))
            .count();
        let removed_instances = self
            .remove_instances
            .iter()
            .filter(|id| built.remove(id))
            .count();
        let (patches, instances) = (self.patches.len(), self.instances.len());
        if !self.patches.is_empty() {
            let mut updates = self.patches;
            // Repainting must not invalidate live contact keys. The renderer
            // still sees the new material revision even with identical geometry.
            for p in &mut updates {
                if let Some(old) = ground.get(&p.id)
                    && old.grid == p.grid
                {
                    p.grid = Arc::clone(&old.grid);
                }
            }
            let tiled: Vec<_> = updates
                .iter()
                .filter(|p| generated(&p.id))
                .map(|p| p.id.clone())
                .collect();
            ground.put_all(updates)?;
            if let Some(seam) = ground
                .seams(&tiled)
                .into_iter()
                .find(|seam| generated(&seam.a) && generated(&seam.b))
            {
                return Err(format!(
                    "open terrain seam between {} and {} ({} samples)",
                    seam.a, seam.b, seam.samples
                ));
            }
        }
        for instance in self.instances {
            built.put(instance)?;
        }

        let prepared = check(&ground, &built)?;

        // All fallible work is over. Wake around changed solids on both
        // sides of the swap, including replacements and removals.
        let mut moved = Vec::new();
        for (a, b) in [(&*terrain, &ground), (&ground, &*terrain)] {
            moved.extend(patches::boxes(
                a.iter().filter(|p| b.get(&p.id) != Some(*p)),
                None,
            ));
        }
        for (a, b) in [(&*objects, &built), (&built, &*objects)] {
            moved.extend(instances::hull_boxes(
                a.iter().filter(|i| b.get(&i.id) != Some(*i)),
            ));
        }
        *terrain = ground;
        *objects = built;
        Ok((
            json!({
                "patches": patches, "instances": instances,
                "removed_patches": removed_patches, "removed_instances": removed_instances,
                "live_patches": terrain.len(), "live_instances": objects.len(),
            }),
            moved,
            prepared,
        ))
    }
}

fn generated(id: &str) -> bool {
    id.strip_prefix("live.")
        .and_then(|s| s.split_once('.'))
        .is_some_and(|(slot, name)| slot.parse::<u32>().is_ok() && name.starts_with("ground."))
}

fn commit(
    g: &WithGuest,
    ctx: &crate::GameCtx<'_>,
    changes: Changes,
    waker: &instances::Waker,
) -> Result<Value, RpcError> {
    let pending =
        with(g, |g| navigation::Pending::read(g, ctx.map_epoch, &changes)).map_err(invalid)?;
    let support = with(g, |g| support::read(g)).map_err(invalid)?;
    let (reply, moved) = {
        let mut terrain = patches::lock();
        let mut objects = instances::lock();
        let before = (terrain.state_rev(), objects.rev());
        let (mut reply, moved, prepared) = changes
            .apply_checked(
                ctx.map_epoch,
                &mut terrain,
                &mut objects,
                |ground, built| {
                    support.check(ground, built)?;
                    pending.map(|p| p.check(ground, built)).transpose()
                },
            )
            .map_err(invalid)?;
        if before.0 != terrain.state_rev() {
            patches::publish_collision(&terrain);
        }
        if before.1 != objects.rev() {
            instances::publish_collision(&objects);
        }
        let keep_flight = prepared
            .as_ref()
            .is_some_and(navigation::Prepared::retains_walk);
        let nonce =
            crate::sim::calls::incursion_commit(ctx.edit_epoch(), ctx.at.map_ticks, keep_flight);
        reply["commit"] = json!(nonce);
        reply["mesh_rev"] = json!(terrain.mesh_rev());
        if let Some(nav) = prepared.as_ref() {
            reply["joins"] = json!(nav.joins());
        }
        if let Some(walk) = navigation::publish(prepared, ctx.map_epoch, nonce) {
            reply["walk"] = json!(walk);
        }
        (reply, moved)
    };

    instances::wake_near(waker, moved);
    Ok(reply)
}

fn check_writer(
    g: &WithGuest,
    probe: &impl Fn(&Guest, &crate::GameCtx<'_>) -> SessionView,
    p: &Value,
    ctx: &crate::GameCtx<'_>,
) -> Result<(), RpcError> {
    with(g, |g| {
        let mut session = probe(g, ctx);
        if !solo(g, &session) {
            return Err(RpcError::new(
                code::INVALID_REQUEST,
                "Incursion requires a solo host",
            ));
        }
        if session.kind == SessionKind::MpHost {
            session.peers = Some(1);
        }
        authorize(
            p,
            ctx.epoch,
            ctx.at.map.as_deref(),
            ctx.at.boundary,
            session,
            ctx.live_session.is_some_and(|live| live(g)),
        )
    })
}

pub(super) fn add_methods<S>(
    agent: &Agent,
    guest: &WithGuest,
    session: &Arc<S>,
    stages: &Arc<Mutex<Stages>>,
) where
    S: Fn(&Guest, &crate::GameCtx<'_>) -> SessionView + Send + Sync + 'static,
{
    let (g, probe, stages) = (Arc::clone(guest), Arc::clone(session), Arc::clone(stages));
    let waker = agent.instance_waker();
    let worker = Arc::new(());
    agent.add_game_method(method::WORLD_REGION_STATUS, Access::Read, stream::status);
    agent.refuse_while_loading(method::WORLD_REGION_SET);
    agent.add_game_method(method::WORLD_REGION_SET, Access::Act, move |p, ctx| {
        check_writer(&g, &*probe, &p, ctx)?;
        let Some(id) = stage_id(&p)? else {
            // Door cuts need no worker. Keep the synchronous small-edit path.
            return commit(&g, ctx, inline(p)?, &waker);
        };
        let upload = {
            let stages = stages.lock().unwrap_or_else(|e| e.into_inner());
            stream::Upload::capture(&stages, id, ctx)?
        };
        let rx = upload.dispatch(&worker)?;
        let (g, probe, stages, waker) = (g.clone(), probe.clone(), stages.clone(), waker.clone());
        ctx.defer_file(Box::new(move |ctx| {
            if ctx.at.boundary != Boundary::Tick {
                return None;
            }
            let candidate = match rx.try_recv() {
                Ok(Ok(next)) => next,
                Ok(Err(e)) => return Some(Err(e)),
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(_) => {
                    return Some(Err(RpcError::new(
                        code::UNAVAILABLE,
                        "section preparation stopped",
                    )));
                }
            };
            Some((|| {
                ctx.check_act()?;
                check_writer(&g, &*probe, &p, ctx)?;
                let mut stages = stages.lock().unwrap_or_else(|e| e.into_inner());
                upload.check(&stages, ctx)?;
                let mut reply = commit(&g, ctx, candidate.changes, &waker)?;
                reply["prepared_sections"] = json!(candidate.sections.len());
                stages.bufs.remove(&id);
                Ok(reply)
            })())
        }));
        Ok(Value::Null)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(p: Value) -> Result<Changes, String> {
        inline(p).map_err(|e| e.message)
    }

    fn object(id: &str) -> Value {
        json!({"id": id, "hulls": [{
            "faces": [{"ring": [[0,0,0], [1,0,0], [0,1,0]], "material":"dev"}],
            "planes": [[0,0,1,0]]
        }]})
    }

    #[test]
    fn stale_epoch_other_maps_remote_and_slice_writes_are_refused() {
        let view = SessionView {
            kind: SessionKind::Local,
            ..Default::default()
        }
        .settle();
        let map = Some("scenarios\\multi\\incursion\\Incursion.map");
        let p = json!({"epoch":7});
        let tick = Boundary::Tick;
        assert!(authorize(&p, 7, map, tick, view.clone(), false).is_ok());
        assert!(authorize(&json!({}), 7, map, tick, view.clone(), false).is_err());
        assert!(authorize(&p, 8, map, tick, view.clone(), false).is_err());
        assert!(authorize(&p, 7, Some("not_incursion"), tick, view.clone(), false).is_err());
        assert!(authorize(&p, 7, map, Boundary::Slice, view.clone(), false).is_err());
        assert!(authorize(&p, 7, map, tick, view.clone(), true).is_err());
        let mut host = SessionView {
            kind: SessionKind::MpHost,
            peers: Some(1),
            ..view
        };
        assert!(authorize(&p, 7, map, tick, host.clone(), false).is_ok());
        host.peers = Some(2);
        assert!(
            authorize(
                &json!({"epoch":7,"confirm_peers":2}),
                7,
                map,
                tick,
                host,
                false
            )
            .is_err()
        );
    }

    #[test]
    fn staged_region_uses_one_connections_bytes_and_exceeds_the_patch_call_limit() {
        let mut stages = Stages::default();
        let cells: Vec<_> = (0..148)
            .map(|i| json!({"id":format!("p{i}"),"at":[i,0],"flat":1}))
            .collect();
        let bytes = serde_json::to_vec(&json!({"patches":cells})).unwrap();
        let stage = stages.put(1, None, bytes[..50].to_vec()).unwrap()["stage"]
            .as_u64()
            .unwrap();
        stages.put(1, Some(stage), bytes[50..].to_vec()).unwrap();
        let req = json!({"epoch":1,"stage":stage});
        assert!(stages.bytes(2, stage).is_err());
        assert!(stage_id(&json!({"stage":stage,"patches":[]})).is_err());
        let used = stage_id(&req).unwrap();
        let wire = staged_wire(stages.bytes(1, stage).unwrap(), stage).unwrap();
        assert_eq!(used, Some(stage));
        let (reply, moved) = wire
            .check()
            .unwrap()
            .apply(
                1,
                &mut patches::Set::default(),
                &mut instances::Set::default(),
            )
            .unwrap();
        assert_eq!(reply["live_patches"], 148);
        assert_eq!(moved.len(), 148);
    }

    #[test]
    fn conflict_rolls_back_removals_and_an_explicit_swap_wakes_both_sets() {
        let (mut ground, mut built) = (patches::Set::default(), instances::Set::default());
        changes(json!({"patches":[{"id":"old","at":[1,2],"flat":0}],"instances":[object("site")]}))
            .unwrap()
            .apply(4, &mut ground, &mut built)
            .unwrap();
        let before = (ground.state_rev(), built.rev());
        let mut edit =
            json!({"patches":[{"id":"new","at":[1,2],"flat":2}],"remove_instances":["site"]});
        assert!(
            changes(edit.clone())
                .unwrap()
                .apply(4, &mut ground, &mut built)
                .is_err()
        );
        assert_eq!((ground.state_rev(), built.rev()), before);
        assert!(built.get("site").is_some());
        assert!(ground.get("old").is_some());
        edit["remove_patches"] = json!(["old"]);
        let (reply, moved) = changes(edit)
            .unwrap()
            .apply(4, &mut ground, &mut built)
            .unwrap();
        assert_eq!(
            reply,
            json!({"patches":1,"instances":0,"removed_patches":1,"removed_instances":1,"live_patches":1,"live_instances":0})
        );
        assert_eq!(moved.len(), 3);
        assert!(ground.get("new").is_some());
        assert!(built.is_empty());
    }

    #[test]
    fn instance_overflow_after_valid_patch_leaves_both_sets_unchanged() {
        let (mut ground, mut built) = (patches::Set::default(), instances::Set::default());
        built.at_epoch(4);
        for i in 0..instances::MAX_INSTANCES {
            built
                .put(instances::parse(&object(&i.to_string()), "i").unwrap())
                .unwrap();
        }
        let before = (ground.state_rev(), built.rev());
        let edit =
            json!({"patches":[{"id":"new","at":[1,2],"flat":2}],"instances":[object("another")]});
        assert!(
            changes(edit)
                .unwrap()
                .apply(4, &mut ground, &mut built)
                .is_err()
        );
        assert_eq!((ground.state_rev(), built.rev()), before);
        assert!(ground.is_empty());
        assert!(changes(json!({"instances":[object("a"),object("a")]})).is_err());
        assert!(changes(json!({"remove_patches":[""]})).is_err());
        assert!(changes(json!({"patches":[{"id":"bad","at":[i64::MIN,0],"flat":0}]})).is_err());
    }
}
