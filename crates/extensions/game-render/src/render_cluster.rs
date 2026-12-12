//! `render.cluster.info`, `.override` and `.file`
//! (docs/extensions/agent/agent-api-render.md, "render.cluster"): the
//! checks over a [`ClusterStore`], the renderer's cluster set as the host
//! publishes it. Every call reads the loaded map's name at the game
//! boundary and serves only a store of that map; a write also names the
//! revision it read.

use crate::render_agent::Hosted;
use agent::{Access, Agent, GameCtx};
use agent_proto::{RpcError, code};
use agent_proto_render::{
    CLUSTER_MAX_BOUNCE_SCALE, CLUSTER_MAX_LIGHTS, RenderCluster, RenderClusterFileParams,
    RenderClusterFileReply, RenderClusterInfo, RenderClusterInfoParams, RenderClusterOverride,
    RenderClusterOverrideFile, RenderClusterOverrideParams, RenderClusterOverrideReply, method,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::BTreeSet;

/// The published cluster set of one map.
pub trait ClusterStore {
    fn map(&self) -> String;
    /// Changes on publication or [`Self::replace`]. Following a moving sky
    /// does not invalidate a pending edit.
    fn revision(&self) -> u64;
    fn count(&self) -> u32;
    /// Cluster `index` as it is, with its override.
    fn cluster(&self, index: u32) -> Option<RenderCluster>;
    /// The clusters whose bounds hold `point`.
    fn at(&self, point: [f32; 3]) -> Vec<u32>;
    fn file(&self) -> RenderClusterOverrideFile;
    /// Replaces every override with `file`'s, which is checked: this map's,
    /// indices in range, ascending.
    fn replace(&mut self, file: &RenderClusterOverrideFile);
}

/// Runs the closure on the published store; `false` when there is none.
pub type ClusterSource = fn(&mut dyn FnMut(&mut dyn ClusterStore)) -> bool;

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, message.into())
}

fn unavailable(message: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, message.into())
}

fn stale(message: impl Into<String>) -> RpcError {
    RpcError::new(code::MISMATCH, message.into())
}

fn parse<T: DeserializeOwned>(v: Value) -> Result<T, RpcError> {
    serde_json::from_value(v).map_err(|e| invalid(e.to_string()))
}

fn answer(v: impl Serialize) -> Result<Value, RpcError> {
    serde_json::to_value(v).map_err(|e| unavailable(e.to_string()))
}

/// Runs `f` on the store of the loaded map.
fn with_loaded<T>(
    hosted: &Hosted,
    ctx: &mut GameCtx<'_>,
    f: impl FnOnce(&str, &mut dyn ClusterStore) -> Result<T, RpcError>,
) -> Result<T, RpcError> {
    let source = hosted.cluster_source().ok_or_else(|| {
        unavailable(
            "render.cluster reads the renderer's cluster set, and nothing registered a source",
        )
    })?;
    let map = ctx
        .read_guest(|m| crate::health::loaded_map_name(m))?
        .ok()
        .filter(|n| !n.is_empty())
        .ok_or_else(|| unavailable("no map is loaded"))?;
    let mut f = Some(f);
    let mut out = None;
    source(&mut |store| {
        if let Some(f) = f.take() {
            let held = store.map();
            out = Some(if held == map {
                f(&map, store)
            } else {
                Err(unavailable(format!(
                    "the cluster set is of {held}, and {map} is loaded"
                )))
            });
        }
    });
    out.unwrap_or_else(|| {
        Err(unavailable(
            "no cluster set is published: Lighting Dynamic has built none",
        ))
    })
}

fn same_map(asked: &str, loaded: &str) -> Result<(), RpcError> {
    if asked == loaded {
        Ok(())
    } else {
        Err(stale(format!(
            "the request is for {asked}, and {loaded} is loaded"
        )))
    }
}

fn same_revision(asked: u64, store: &dyn ClusterStore) -> Result<(), RpcError> {
    let now = store.revision();
    if asked == now {
        Ok(())
    } else {
        Err(stale(format!(
            "revision {asked} is stale: it is {now}; read again"
        )))
    }
}

fn cluster(store: &dyn ClusterStore, index: u32) -> Result<RenderCluster, RpcError> {
    store
        .cluster(index)
        .ok_or_else(|| invalid(format!("no cluster {index}: the map has {}", store.count())))
}

/// Refuses what the renderer would drop or clamp.
fn check(edit: &RenderClusterOverride, cluster: &RenderCluster) -> Result<(), RpcError> {
    let index = cluster.index;
    if *edit == RenderClusterOverride::default() {
        return Err(invalid(format!(
            "cluster {index}: an override sets hemi, bounce or lights; clear removes one"
        )));
    }
    if edit
        .hemi
        .is_some_and(|h| h.iter().flatten().any(|v| !v.is_finite() || *v < 0.0))
    {
        return Err(invalid(format!(
            "cluster {index}: hemi values are finite and at least 0"
        )));
    }
    if edit
        .bounce
        .is_some_and(|b| !(0.0..=CLUSTER_MAX_BOUNCE_SCALE).contains(&b))
    {
        return Err(invalid(format!(
            "cluster {index}: bounce is 0 to {CLUSTER_MAX_BOUNCE_SCALE}"
        )));
    }
    let Some(lights) = &edit.lights else {
        return Ok(());
    };
    if lights.len() > CLUSTER_MAX_LIGHTS {
        return Err(invalid(format!(
            "cluster {index}: at most {CLUSTER_MAX_LIGHTS} lights"
        )));
    }
    let mut seen = BTreeSet::new();
    for id in lights {
        if !seen.insert(*id) {
            return Err(invalid(format!(
                "cluster {index}: light {id} is named twice"
            )));
        }
        if !cluster
            .lights
            .iter()
            .chain(&cluster.spare)
            .any(|l| l.id == *id)
        {
            return Err(invalid(format!(
                "cluster {index}: it has no candidate light {id}"
            )));
        }
    }
    Ok(())
}

fn info(
    p: RenderClusterInfoParams,
    map: &str,
    store: &dyn ClusterStore,
) -> Result<RenderClusterInfo, RpcError> {
    let clusters = match (p.index, p.at) {
        (Some(_), Some(_)) => return Err(invalid("index or at, not both")),
        (Some(i), None) => vec![cluster(store, i)?],
        (None, Some(at)) => store
            .at(at)
            .into_iter()
            .filter_map(|i| store.cluster(i))
            .collect(),
        (None, None) => Vec::new(),
    };
    Ok(RenderClusterInfo {
        map: map.to_owned(),
        revision: store.revision(),
        count: store.count(),
        clusters,
    })
}

fn one(
    p: RenderClusterOverrideParams,
    loaded: &str,
    store: &mut dyn ClusterStore,
) -> Result<RenderClusterOverrideReply, RpcError> {
    let (index, write) = match p {
        RenderClusterOverrideParams::Get { map, index } => {
            if let Some(map) = map {
                same_map(&map, loaded)?;
            }
            cluster(store, index)?;
            (index, None)
        }
        RenderClusterOverrideParams::Set {
            map,
            revision,
            index,
            edit,
        } => {
            same_map(&map, loaded)?;
            same_revision(revision, store)?;
            check(&edit, &cluster(store, index)?)?;
            (index, Some(Some(edit)))
        }
        RenderClusterOverrideParams::Clear {
            map,
            revision,
            index,
        } => {
            same_map(&map, loaded)?;
            same_revision(revision, store)?;
            cluster(store, index)?;
            (index, Some(None))
        }
    };
    if let Some(edit) = write {
        let mut file = store.file();
        file.clusters.retain(|(i, _)| *i != index);
        file.clusters.extend(edit.map(|e| (index, e)));
        file.clusters.sort_by_key(|(i, _)| *i);
        store.replace(&file);
    }
    let edit = cluster(store, index)?.edit;
    Ok(RenderClusterOverrideReply {
        map: loaded.to_owned(),
        revision: store.revision(),
        index,
        edit,
    })
}

fn whole(
    p: RenderClusterFileParams,
    loaded: &str,
    store: &mut dyn ClusterStore,
) -> Result<RenderClusterFileReply, RpcError> {
    match p {
        RenderClusterFileParams::Get { map } => {
            if let Some(map) = map {
                same_map(&map, loaded)?;
            }
        }
        RenderClusterFileParams::Apply { revision, mut file } => {
            same_map(&file.map, loaded)?;
            same_revision(revision, store)?;
            // All or nothing: every entry is checked before any is applied.
            let mut seen = BTreeSet::new();
            for (index, edit) in &file.clusters {
                if !seen.insert(*index) {
                    return Err(invalid(format!("cluster {index} is in the file twice")));
                }
                check(edit, &cluster(store, *index)?)?;
            }
            file.clusters.sort_by_key(|(i, _)| *i);
            store.replace(&file);
        }
    }
    Ok(RenderClusterFileReply {
        revision: store.revision(),
        file: store.file(),
    })
}

/// Adds `render.cluster.*` over `hosted`'s source.
pub(crate) fn add_methods(agent: &Agent, hosted: &'static Hosted) {
    agent.add_game_method(method::RENDER_CLUSTER_INFO, Access::Read, move |v, ctx| {
        let p: RenderClusterInfoParams = if v.is_null() {
            Default::default()
        } else {
            parse(v)?
        };
        answer(with_loaded(hosted, ctx, |map, store| info(p, map, store))?)
    });
    agent.add_game_method(
        method::RENDER_CLUSTER_OVERRIDE,
        Access::Act,
        move |v, ctx| {
            let p: RenderClusterOverrideParams = parse(v)?;
            answer(with_loaded(hosted, ctx, |map, store| one(p, map, store))?)
        },
    );
    agent.add_game_method(method::RENDER_CLUSTER_FILE, Access::Act, move |v, ctx| {
        let p: RenderClusterFileParams = parse(v)?;
        answer(with_loaded(hosted, ctx, |map, store| whole(p, map, store))?)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto_render::{RenderClusterLight, RenderClusterLightWhy};
    use serde_json::json;
    use std::sync::Mutex;
    use std::sync::mpsc::sync_channel;
    use std::time::Duration;

    /// Three clusters, each with candidate lights 10 and 11, holding 10.
    struct Fake {
        revision: u64,
        file: RenderClusterOverrideFile,
    }

    static STORE: Mutex<Option<Fake>> = Mutex::new(None);

    impl ClusterStore for Fake {
        fn map(&self) -> String {
            "lockout".into()
        }
        fn revision(&self) -> u64 {
            self.revision
        }
        fn count(&self) -> u32 {
            3
        }
        fn cluster(&self, index: u32) -> Option<RenderCluster> {
            let light = |id| RenderClusterLight {
                id,
                strength: 1.0,
                why: RenderClusterLightWhy::Strongest,
            };
            (index < 3).then(|| RenderCluster {
                index,
                lights: vec![light(10)],
                spare: vec![light(11)],
                edit: self
                    .file
                    .clusters
                    .iter()
                    .find(|(i, _)| *i == index)
                    .map(|(_, e)| e.clone()),
                ..Default::default()
            })
        }
        fn at(&self, _: [f32; 3]) -> Vec<u32> {
            vec![0, 2]
        }
        fn file(&self) -> RenderClusterOverrideFile {
            self.file.clone()
        }
        fn replace(&mut self, file: &RenderClusterOverrideFile) {
            self.file = file.clone();
            self.revision += 1;
        }
    }

    fn source(f: &mut dyn FnMut(&mut dyn ClusterStore)) -> bool {
        match STORE.lock().unwrap().as_mut() {
            Some(s) => {
                f(s);
                true
            }
            None => false,
        }
    }

    struct Guest(guest_layout::testing::FakeGuest);

    impl Guest {
        fn of(map: &str) -> Self {
            let mut g = guest_layout::testing::FakeGuest::new();
            let at = guest_layout::global::CACHE_MAP_NAME.base;
            g.map(at, 32);
            g.put(at, map.as_bytes());
            Guest(g)
        }
    }

    impl agent::Reader for Guest {
        fn status(&mut self) -> agent::GameStatus {
            agent::GameStatus {
                tick: Some(1),
                ..Default::default()
            }
        }
        fn objects(&mut self) -> Result<Vec<agent_proto::Object>, String> {
            Ok(Vec::new())
        }
        fn with_guest(&mut self, f: &mut dyn FnMut(&mut dyn guest_layout::GuestMemory)) -> bool {
            f(&mut self.0);
            true
        }
    }

    #[test]
    fn writes_are_checked_against_the_loaded_map_and_revision() {
        let hosted: &'static Hosted = Box::leak(Box::new(Hosted::new()));
        let agent = Agent::new();
        add_methods(&agent, hosted);
        let (tx, rx) = sync_channel(16);
        let conn = agent.connect(tx);
        let ask = |map: &str, m: &str, p: Value| -> Value {
            agent.submit(
                conn,
                &json!({"jsonrpc": "2.0", "id": 1, "method": m, "params": p}).to_string(),
            );
            agent.on_tick(&mut Guest::of(map));
            serde_json::from_str(&rx.recv_timeout(Duration::from_secs(5)).expect("an answer"))
                .unwrap()
        };
        let info = |p: Value| ask("lockout", method::RENDER_CLUSTER_INFO, p);
        let one = |p: Value| ask("lockout", method::RENDER_CLUSTER_OVERRIDE, p);
        let file = |p: Value| ask("lockout", method::RENDER_CLUSTER_FILE, p);

        assert_eq!(
            info(Value::Null)["error"]["code"],
            code::UNAVAILABLE,
            "no source"
        );
        hosted.set_cluster_source(source);
        assert_eq!(
            info(Value::Null)["error"]["code"],
            code::UNAVAILABLE,
            "nothing published"
        );
        *STORE.lock().unwrap() = Some(Fake {
            revision: 5,
            file: RenderClusterOverrideFile {
                map: "lockout".into(),
                clusters: Vec::new(),
            },
        });
        let other = ask("ascension", method::RENDER_CLUSTER_INFO, Value::Null);
        assert_eq!(
            other["error"]["code"],
            code::UNAVAILABLE,
            "another map's set: {other}"
        );

        let at = info(json!({"at": [0.0, 0.0, 0.0]}));
        assert_eq!(
            (
                at["result"]["map"].as_str(),
                at["result"]["revision"].as_u64()
            ),
            (Some("lockout"), Some(5))
        );
        assert_eq!(at["result"]["clusters"][1]["index"], 2, "{at}");
        assert_eq!(at["result"]["clusters"][1]["override"], Value::Null);
        assert_eq!(
            info(json!({"index": 3}))["error"]["code"],
            code::INVALID_PARAMS
        );

        let set = |revision: u64, map: &str, edit: Value| {
            one(
                json!({"action": "set", "map": map, "revision": revision, "index": 1, "override": edit}),
            )
        };
        assert_eq!(
            set(4, "lockout", json!({"bounce": 1.0}))["error"]["code"],
            code::MISMATCH
        );
        assert_eq!(
            set(5, "ascension", json!({"bounce": 1.0}))["error"]["code"],
            code::MISMATCH
        );
        for bad in [
            json!({}),
            json!({"bounce": 4.5}),
            json!({"hemi": [[-1.0, 0.0, 0.0], [0.0, 0.0, 0.0]]}),
            json!({"lights": [12]}),
            json!({"lights": [10, 10]}),
        ] {
            assert_eq!(
                set(5, "lockout", bad.clone())["error"]["code"],
                code::INVALID_PARAMS,
                "{bad}"
            );
        }
        let done = set(5, "lockout", json!({"lights": [11, 10]}));
        assert_eq!(done["result"]["revision"], 6, "{done}");
        assert_eq!(done["result"]["override"]["lights"], json!([11, 10]));

        // A file with one bad entry applies none of it.
        let apply = |revision: u64, clusters: Value| {
            file(
                json!({"action": "apply", "revision": revision, "file": {"map": "lockout", "clusters": clusters}}),
            )
        };
        let bad = apply(6, json!([[0, {"bounce": 2.0}], [9, {"bounce": 2.0}]]));
        assert_eq!(bad["error"]["code"], code::INVALID_PARAMS, "{bad}");
        let held = file(json!({"action": "get"}));
        assert_eq!(
            held["result"]["file"]["clusters"],
            json!([[1, {"lights": [11, 10]}]]),
            "{held}"
        );
        let all = apply(6, json!([[2, {"bounce": 2.0}], [0, {"bounce": 0.0}]]));
        assert_eq!(
            all["result"]["file"]["clusters"],
            json!([[0, {"bounce": 0.0}], [2, {"bounce": 2.0}]]),
            "{all}"
        );

        let cleared = one(json!({"action": "clear", "map": "lockout", "revision": 7, "index": 0}));
        assert_eq!(cleared["result"]["override"], Value::Null, "{cleared}");
        assert_eq!(apply(8, json!([]))["result"]["file"]["clusters"], json!([]));
    }
}
