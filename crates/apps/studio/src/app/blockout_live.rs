//! Block-out into the running game (docs/apps/studio/blockout.md, "Into the
//! running game"): a brush edited in Studio shows in the paired game at once
//! as a **live instance**, a convex solid the game draws and collides with
//! beside its structure (`world.instance.*`, docs/extensions/agent/agent-api-edit.md,
//! "Live instances"), and the structure is built again only on an explicit
//! reload. The reload is the bake: the instances are dropped with it.
//!
//! What goes as what ([`plan`]):
//!
//! | Edit since the structure was built | The game |
//! |---|---|
//! | a brush added | an instance of it |
//! | a brush moved, resized, turned or given a material | an instance of its new shape; the built structure still has the old shape drawn, and its collision is committed again without it (`edit.collision.pairs`, `.stage`, `.commit` `rebuild`) |
//! | a brush removed | the structure's collision is committed again without it; its old faces stay drawn until the bake |
//! | a brush back as it was built | its instance is removed |
//! | a piece, clip or cut brush, another map or base | not live: a Problems row, and the map needs `workspace::build` and `map.reload` |
//! | a group or a kind | nothing |
//!
//! The edit is the document the structure was built from and the document
//! now ([`Live::baked`], [`Pending`]): edits made before the game is next
//! driven are one. The calls go through [`GameLink`], so they are tested
//! against an invented game (`blockout_live_tests.rs`). A game that does not
//! draw, collide with or give bodies to instances yet says so in its answer
//! (`drawn`, `collides`, `bodies`; a reply with no `bodies` is false), and the edit falls back, named, as every other that cannot
//! go.
//!
//! [`StructureEncoder`] makes the level collision blocks of a `Built`
//! (`collision_build::coll::stage_blocks`, the structure MOPP, every leaf in
//! cluster 0) for the collision commit.

use std::collections::{BTreeMap, BTreeSet};

use agent_proto::hot::{COLLISION_BLOCKS, encode_base64};
use blockout_build::{Built, Document, Form, Instance};
use serde_json::{Value, json};

use crate::api::checks::Severity;

use super::problems::Problem;

/// The Problems row this module writes.
pub const CODE: &str = "blockout.live.reload";
/// Bytes a stage sends inline: more go ahead in `edit.stage.put` chunks.
pub const INLINE_BYTES: usize = 256 << 10;
/// Instances in one `world.instance.set`.
const CHUNK: usize = 32;

/// The edit not yet sent: what the document is now.
#[derive(Clone, Debug)]
pub struct Pending {
    pub after: Document,
    /// What it builds to, when it does.
    pub new: Option<Built>,
}

/// How a run came out.
#[derive(Clone, Debug, PartialEq)]
pub enum Done {
    Nothing,
    /// The calls sent, in order.
    Live { calls: Vec<String> },
    /// The reason the game was not reached; the map needs a rebuild and a
    /// reload.
    Reload(String),
}

/// The mode's state of the live path.
#[derive(Debug, Default)]
pub struct Live {
    /// The document the game's structure was built from: what the
    /// instances are measured against.
    pub baked: Option<Document>,
    pub pending: Option<Pending>,
    /// The instances the game holds, as sent.
    pub held: BTreeMap<String, Instance>,
    /// Brushes of the built structure whose old shape the game's collision
    /// no longer has and its picture still does.
    pub stale: BTreeSet<String>,
    /// The game is to be told to drop its instances: the structure was
    /// built again.
    pub bake_pending: bool,
    /// Why the game does not show the document, until an edit goes live.
    pub reload: Option<String>,
    /// The last run, for `blockout.mode`.
    pub last: Option<Done>,
    /// Runs that sent calls.
    pub sent: u64,
}

impl Live {
    /// Notes an edit from `before` to `after`: the first `before` is what
    /// the structure was built from, and the edit joins the one pending.
    pub fn push(&mut self, before: Document, after: Document, new: Option<Built>) {
        self.baked.get_or_insert(before);
        self.pending = Some(Pending { after, new });
    }

    /// The structure was built again from `doc`: the game's instances are
    /// gone with it, and the next edit is measured against `doc`.
    pub fn bake(&mut self, doc: Document) {
        self.baked = Some(doc);
        self.held.clear();
        self.stale.clear();
        self.pending = None;
        self.bake_pending = true;
        self.reload = None;
        self.last = None;
    }

    /// Records how a run came out.
    pub fn finish(&mut self, done: Done) {
        match &done {
            Done::Live { .. } => {
                self.sent += 1;
                self.reload = None;
            }
            Done::Reload(why) => self.reload = Some(why.clone()),
            Done::Nothing => {}
        }
        self.last = Some(done);
    }

    /// What the bench says of the live state, or nothing when no brush is
    /// live: "2 brushes live as instances; reload to bake".
    pub fn line(&self) -> Option<String> {
        let n = self.held.len();
        if n == 0 && self.stale.is_empty() {
            return None;
        }
        let noun = if n == 1 { "brush" } else { "brushes" };
        let mut line = format!("{n} {noun} live as instances; reload to bake");
        if !self.stale.is_empty() {
            let m = self.stale.len();
            line.push_str(&format!(
                " ({m} built {} still drawn as it was)",
                if m == 1 { "shape is" } else { "shapes are" }
            ));
        }
        Some(line)
    }

    /// The Problems rows: the fallback, named.
    pub fn problem_rows(&self, map: &str) -> Vec<Problem> {
        self.reload
            .iter()
            .map(|why| Problem {
                source: "build",
                area: "blockout".to_owned(),
                code: CODE.to_owned(),
                severity: Severity::Warning,
                message: format!(
                    "the paired game does not show this edit: {why}. The map needs workspace::build and map.reload"
                ),
                target: map.to_owned(),
                path: None,
                asset: None,
                tool: None,
                field: None,
                at: None,
            })
            .collect()
    }

    /// The state as the socket answers it.
    pub fn json(&self) -> Value {
        json!({
            "pending": self.pending.is_some(),
            "instances": self.held.keys().collect::<Vec<_>>(),
            "stale": self.stale,
            "sent": self.sent,
            "reload": self.reload,
            "line": self.line(),
        })
    }
}

/// One call's failure.
#[derive(Clone, Debug, PartialEq)]
pub struct GameError {
    /// The game answered `MISMATCH`.
    pub mismatch: bool,
    pub message: String,
}

/// The game's agent socket.
pub trait GameLink {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, GameError>;
}

/// The collision of a built structure, as `edit.collision.stage` takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocks {
    /// The eight blocks in [`COLLISION_BLOCKS`] order: count and bytes.
    pub bsp: Vec<(u32, Vec<u8>)>,
    /// The per-leaf block: count and bytes.
    pub leaves: (u32, Vec<u8>),
    pub mopp: Vec<u8>,
}

/// What a build comes to in collision bytes.
pub trait Encoder {
    fn collision(&self, doc: &Document, built: &Built) -> Result<Blocks, String>;
    /// The collision of a map whose last brush is gone: the game takes no
    /// empty one.
    fn nothing(&self) -> Result<Blocks, String>;
}

/// The encoder of the game's own formats.
pub struct StructureEncoder;

impl Encoder for StructureEncoder {
    fn collision(&self, _: &Document, built: &Built) -> Result<Blocks, String> {
        Blocks::of(&built.brushed.collision)
    }

    fn nothing(&self) -> Result<Blocks, String> {
        Blocks::of(&starter_map::ground::nothing_solid().map_err(|e| e.to_string())?)
    }
}

impl Blocks {
    /// `bsp` in the game's own formats, every leaf in cluster 0.
    pub fn of(bsp: &tags::collision::Bsp) -> Result<Blocks, String> {
        Self::over(bsp, &[])
    }

    /// [`Self::of`] for a map whose level MOPP is `built`: the placed objects
    /// it names, which keep collision of their own, stay solid to bodies.
    pub fn over(bsp: &tags::collision::Bsp, built: &[u8]) -> Result<Blocks, String> {
        let staged = geometry_edit::collision_build::coll::stage_blocks(bsp);
        let mut blocks = Vec::new();
        for name in COLLISION_BLOCKS.iter().copied() {
            let b = staged
                .iter()
                .find(|b| b.name == name)
                .ok_or_else(|| format!("the collision has no {name} block"))?;
            blocks.push((b.count, b.bytes.clone()));
        }
        let mopp = geometry_edit::collision_build::level::rebuild_mopp(bsp, built).map_err(|e| format!("the collision's MOPP: {e}"))?;
        let leaves = bsp.leaves.len();
        Ok(Blocks { bsp: blocks, leaves: (leaves as u32, vec![0; 8 * leaves]), mopp })
    }
}

/// What the game is to hold.
#[derive(Debug, PartialEq)]
pub struct Plan {
    /// Every instance wanted: the brushes that differ from the built structure.
    pub want: BTreeMap<String, Instance>,
    /// Those the game does not hold as wanted.
    pub set: Vec<Instance>,
    /// Those the game holds and no longer wants.
    pub remove: Vec<String>,
    /// Built brushes whose old shape the structure's collision loses.
    pub stale: BTreeSet<String>,
    /// Whether the structure's collision is committed again.
    pub collision: bool,
}

fn same_geometry(a: &blockout_build::Brush, b: &blockout_build::Brush) -> bool {
    a.shape == b.shape && a.size == b.size && a.param == b.param && a.at == b.at && a.yaw == b.yaw
}

/// What `after` asks of a game that holds the structure built from `baked`
/// and the instances `held`, or why that cannot be shown without a rebuild.
pub fn plan(
    baked: &Document,
    after: &Document,
    held: &BTreeMap<String, Instance>,
    held_stale: &BTreeSet<String>,
) -> Result<Plan, String> {
    if baked.map != after.map || baked.base != after.base {
        return Err("the map or its base changed".to_owned());
    }
    let others = |d: &Document| -> BTreeMap<String, blockout_build::Brush> {
        d.brushes.iter().filter(|b| b.form != Form::Structure).map(|b| (b.id.clone(), b.clone())).collect()
    };
    let (was, now) = (others(baked), others(after));
    for id in was.keys().chain(now.keys()) {
        match (was.get(id), now.get(id)) {
            (Some(a), Some(b)) if same_geometry(a, b) && a.faces == b.faces && a.form == b.form => {}
            (a, b) => {
                let form = b.or(a).map_or("brush", |b| b.form.name());
                return Err(format!(
                    "{id} is a {form}: pieces go by world.placement.edit, and a clip or a cut changes the brushes around it"
                ));
            }
        }
    }
    let structure = |d: &Document| -> Vec<String> {
        d.brushes.iter().filter(|b| b.form == Form::Structure).map(|b| b.id.clone()).collect()
    };
    let mut want = BTreeMap::new();
    let mut stale = BTreeSet::new();
    for id in structure(after) {
        let now = blockout_build::instance(after, &id).map_err(|e| e.to_string())?;
        let built = baked.brush(&id).filter(|b| b.form == Form::Structure);
        let same_as_built = match built {
            Some(_) => blockout_build::instance(baked, &id).map_err(|e| e.to_string())? == now,
            None => false,
        };
        if !same_as_built {
            want.insert(id.clone(), now);
        }
        if let (Some(b), Some(a)) = (built, after.brush(&id))
            && !same_geometry(b, a)
        {
            stale.insert(id);
        }
    }
    for id in structure(baked) {
        if after.brush(&id).is_none_or(|b| b.form != Form::Structure) {
            stale.insert(id);
        }
    }
    if !want.is_empty() || !stale.is_empty() || !held.is_empty() {
        // A cut shapes the structure around any of it.
        if let Some(cut) = baked.brushes.iter().chain(&after.brushes).find(|b| b.form == Form::Cut) {
            return Err(format!("{} is a cut: it shapes the structure around an edit", cut.id));
        }
    }
    let set = want.iter().filter(|(id, i)| held.get(*id) != Some(*i)).map(|(_, i)| i.clone()).collect();
    let remove = held.keys().filter(|id| !want.contains_key(*id)).cloned().collect();
    let collision = stale != *held_stale;
    Ok(Plan { want, set, remove, stale, collision })
}

/// Calls and what they were, in order.
struct Sender<'a> {
    game: &'a mut dyn GameLink,
    calls: Vec<String>,
}

impl Sender<'_> {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.calls.push(method.to_owned());
        self.game.call(method, params).map_err(|e| {
            if e.mismatch {
                format!("{method}: the game holds other bytes than this edit starts from ({})", e.message)
            } else {
                format!("{method}: {}", e.message)
            }
        })
    }
}

fn instance_json(i: &Instance) -> Value {
    let mut v = serde_json::to_value(i).unwrap_or(Value::Null);
    v["light"] = json!("quick");
    v
}

/// Sends the pending edit to the game and records what it holds. Never
/// silently: a [`Done::Reload`] carries why.
pub fn run(game: &mut dyn GameLink, enc: &dyn Encoder, live: &mut Live) -> Done {
    let (Some(baked), Some(p)) = (live.baked.clone(), live.pending.take()) else {
        return Done::Nothing;
    };
    let wanted = match plan(&baked, &p.after, &live.held, &live.stale) {
        Ok(w) => w,
        Err(why) => return Done::Reload(why),
    };
    if wanted.set.is_empty() && wanted.remove.is_empty() && !wanted.collision {
        return Done::Nothing;
    }
    let mut s = Sender { game, calls: Vec::new() };
    match send(&mut s, enc, &p, &wanted) {
        Ok(()) => {
            live.held = wanted.want;
            live.stale = wanted.stale;
            Done::Live { calls: s.calls }
        }
        Err(why) => Done::Reload(why),
    }
}

fn send(s: &mut Sender<'_>, enc: &dyn Encoder, p: &Pending, plan: &Plan) -> Result<(), String> {
    for chunk in plan.set.chunks(CHUNK) {
        let reply = s.call("world.instance.set", json!({"instances": chunk.iter().map(instance_json).collect::<Vec<_>>()}))?;
        if reply["drawn"] != json!(true) || reply["collides"] != json!(true) || reply["bodies"] != json!(true) {
            return Err(format!(
                "the game keeps instances but does not show this edit yet: it does not draw, collide with or give bodies to them (drawn {}, collides {}, bodies {})",
                reply["drawn"], reply["collides"], reply["bodies"]
            ));
        }
    }
    if !plan.remove.is_empty() {
        s.call("world.instance.remove", json!({"ids": plan.remove}))?;
    }
    if plan.collision {
        let blocks = match &p.new {
            Some(new) => enc.collision(&p.after, new)?,
            None if !p.after.has_structure() => enc.nothing()?,
            None => return Err("the block-out does not build, so its collision cannot be committed".to_owned()),
        };
        commit(s, &p.after.map, &blocks)?;
    }
    Ok(())
}

/// Makes `blocks` the collision of the structure of the game's map `map`.
fn commit(s: &mut Sender<'_>, map: &str, blocks: &Blocks) -> Result<(), String> {
    let epoch = s.call("edit.map", json!({}))?["epoch"].clone();
    let tags = s.call("edit.tags", json!({"group": "sbsp", "limit": 16}))?;
    let list = tags["tags"].as_array().cloned().unwrap_or_default();
    let tag = list
        .iter()
        .find(|t| t["name"].as_str().is_some_and(|n| n.contains(map)))
        .or_else(|| list.first())
        .map(|t| t["tag"].clone())
        .ok_or("the game's map has no structure BSP")?;
    let target = json!({"structure": tag});
    let held = s.call("edit.collision.pairs", json!({"target": target}))?;
    let params = stage_params(s, &epoch, &target, blocks)?;
    let staged = s.call("edit.collision.stage", params)?;
    s.call(
        "edit.collision.commit",
        json!({
            "epoch": epoch,
            "stage": staged["stage"],
            "mode": "rebuild",
            "keep_pathfinding": true,
            "was": held["pairs"],
        }),
    )?;
    Ok(())
}

/// Takes the ground the map was built with out of the game, which has it as
/// live patches from here on (docs/apps/studio/ground.md, "In the built map"):
/// `solid` is what else is solid, `None` when the game's collision is without
/// the ground already, and `parts` are what the ground is drawn as.
pub fn take_ground_out(
    game: &mut dyn GameLink,
    map: &str,
    solid: Option<&Blocks>,
    parts: &[[usize; 2]],
) -> Result<(), String> {
    let mut s = Sender { game, calls: Vec::new() };
    if let Some(solid) = solid {
        commit(&mut s, map, solid)?;
    }
    for [cluster, part] in parts {
        s.call("render.toggle", json!({"name": format!("structure.cluster{cluster}.part{part}"), "on": false}))?;
    }
    Ok(())
}

/// The game is told the structure was built again: its instances go.
pub fn run_bake(game: &mut dyn GameLink, live: &mut Live) -> Done {
    live.bake_pending = false;
    let mut s = Sender { game, calls: Vec::new() };
    match s.call("world.instance.clear", json!({})) {
        Ok(_) => Done::Live { calls: s.calls },
        Err(why) => Done::Reload(why),
    }
}

/// The stage's request: the blocks inline, or ahead as `edit.stage.put`
/// chunks when they are many.
fn stage_params(s: &mut Sender<'_>, epoch: &Value, target: &Value, b: &Blocks) -> Result<Value, String> {
    let total: usize = b.bsp.iter().map(|(_, r)| r.len()).sum::<usize>() + b.leaves.1.len() + b.mopp.len();
    let mut put: Option<u64> = None;
    if total > INLINE_BYTES {
        let mut all = Vec::with_capacity(total);
        for (_, raw) in &b.bsp {
            all.extend_from_slice(raw);
        }
        all.extend_from_slice(&b.leaves.1);
        all.extend_from_slice(&b.mopp);
        for chunk in all.chunks(INLINE_BYTES) {
            let mut p = json!({"bytes": encode_base64(chunk)});
            if let Some(id) = put {
                p["stage"] = json!(id);
            }
            let r = s.call("edit.stage.put", p)?;
            put = r["stage"].as_u64();
        }
    }
    let mut at = 0usize;
    let mut bytes = |raw: &[u8]| -> Value {
        let v = match put {
            Some(stage) => json!({"stage": stage, "at": at, "len": raw.len()}),
            None => json!(encode_base64(raw)),
        };
        at += raw.len();
        v
    };
    let mut blocks = serde_json::Map::new();
    for (name, (count, raw)) in COLLISION_BLOCKS.iter().zip(&b.bsp) {
        blocks.insert((*name).to_owned(), json!({"count": count, "bytes": bytes(raw)}));
    }
    let leaves = json!({"count": b.leaves.0, "bytes": bytes(&b.leaves.1)});
    let mopp = bytes(&b.mopp);
    Ok(json!({"epoch": epoch, "target": target, "blocks": blocks, "leaves": leaves, "mopp": mopp}))
}

#[cfg(test)]
#[path = "blockout_live_tests.rs"]
mod tests;
