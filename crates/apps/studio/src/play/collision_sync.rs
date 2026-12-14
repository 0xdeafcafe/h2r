//! Collision live: the Modeling tool's collision edits sent to a paired
//! game as `edit.collision.stage`, then `edit.collision.commit`
//! (docs/apps/studio/realtime-edits.md, "Collision" and "The editor";
//! docs/tools/mesh-edit/modeling.md, "In a running game"; docs/extensions/agent/agent-api.md,
//! "Collision edits"). Three documents make them:
//!
//! * a solid added to a structure's level collision
//!   (`GeometrySession::collision_boxes`);
//! * a sculpted structure cluster, whose level collision the stroke
//!   rebuilt (`geometry_edit::GeometrySession::live_collision`);
//! * an edited `coll` BSP, compiled again the same way.
//!
//! The model is [`super::raw_sync`]'s, per BSP ([`Key`]: a tag and its
//! [`Site`]):
//!
//! * The **baseline** ([`Held`]) is what the game holds for a structure's
//!   level collision beyond its loaded file: the hash of the blocks it was
//!   last committed and the pairs the commit's receipt named. A structure
//!   with no baseline holds the file's blocks at the file's pairs.
//! * A **want** ([`CollisionWant`]) is what the documents say: the blocks
//!   `geometry_edit::level_collision::LevelEdit::stage` makes for a solid
//!   added to the level, beside the file's blocks and pairs. A structure
//!   the baseline holds and the documents no longer change wants the
//!   file's blocks back, so an undo stages them again.
//! * A difference goes as one stage, then one commit naming the pairs the
//!   game holds as `was`. The commit is `append` when no indexed block
//!   shrinks, else `rebuild`. It asks for the BSP activation whenever the
//!   stage's reply says the game has one, so Havok bodies match the
//!   collision rays see.
//!
//! A want goes once it has held still for [`QUIET`]: a drag or a run of
//! strokes is one stage and one commit when it stops, not one per step.
//! Only a structure's commit asks for the activation; a `coll` BSP's
//! bodies keep their shape until the object is made again. A sculpted
//! structure's commit, and an undo back to the file, say
//! `keep_pathfinding`: the game keeps the pathfinding it holds (the
//! file's), which the save writes again.
//!
//! Blocks over [`INLINE_BYTES`] go ahead in `edit.stage.put` chunks, so no
//! request line passes the game's 1 MiB limit. A refusal holds the row
//! under Reload, and a `MISMATCH` holds it as a conflict, until the
//! documents change or the user sends again. Sending again after a
//! mismatch commits against the pairs the game said it holds.
//!
//! The Modeling tool's collision box makes the edits
//! (`ModelAction::AddCollisionBox`, `geometry.collision.add_box`;
//! docs/tools/mesh-edit/modeling.md) through `App::set_level_collision`; with
//! `GeometrySession::collision_boxes` empty and no collision in the geometry
//! session nothing is sent.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use agent_proto::hot::{COLLISION_BLOCKS, COLLISION_LEAF_CLUSTERS, COLLISION_MOPP, encode_base64};
use geometry_edit::level_collision::LevelEdit;
use geometry_edit::live::{LiveBlocks, LiveCollision, Site};
use map::TagId;

use super::tag_sync::{self, Effect};
use super::*;

/// Ids of collision requests: apart from the tag batches' and
/// [`super::raw_sync`]'s.
const ID_BASE: u64 = 2 << 48;
/// Bytes a stage sends inline; more go ahead in `edit.stage.put` chunks of
/// this size (base64 makes a third more).
pub(crate) const INLINE_BYTES: usize = 256 << 10;

/// What a Pending row says for a solid appended to the level.
pub(crate) const APPEND_NOTE: &str = "rays see the new collision next tick; bodies after the BSP activation";
/// What a Pending row says when indices change.
pub(crate) const REBUILD_NOTE: &str = "the level rebuilds for a moment";
/// What a Pending row adds when the game keeps a sculpted structure's
/// pathfinding.
pub(crate) const PATHFINDING_NOTE: &str = "AI pathfinding follows on a reload";
/// What a Pending row says for a `coll` BSP.
pub(crate) const COLL_NOTE: &str = "rays see the new collision next tick; bodies when the object is made again";
/// How long a want holds still before it goes.
pub(crate) const QUIET: Duration = Duration::from_millis(250);

/// One BSP: its tag's datum and where in the tag.
pub(crate) type Key = (u32, Site);

/// What a Pending row says when the game has no BSP activation.
pub(crate) const NO_ACTIVATION_NOTE: &str =
    "rays see the new collision next tick; bodies keep the old shape until the next BSP switch";

/// Blocks whose indices something else keeps: `append` may not shrink
/// them.
const INDEXED: [&str; 6] = ["planes", "leaves", "surfaces", "edges", "vertices", COLLISION_LEAF_CLUSTERS];

/// Pairs as `was` names them: `(count, address)` by block name.
pub(crate) type Pairs = BTreeMap<&'static str, (u32, u32)>;

/// A structure's level collision as blocks.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Blocks {
    /// The eight collision blocks in [`COLLISION_BLOCKS`] order: count and
    /// bytes.
    pub bsp: Vec<(u32, Vec<u8>)>,
    /// The per-leaf block (`sbsp+0x2c`): count and bytes.
    pub leaves: (u32, Vec<u8>),
    /// The `sbsp+0x1e0` block.
    pub mopp: Vec<u8>,
}

impl Blocks {
    fn hash(&self) -> u64 {
        let mut h = DefaultHasher::new();
        Hash::hash(self, &mut h);
        h.finish()
    }

    fn len(&self) -> usize {
        self.bsp.iter().map(|(_, b)| b.len()).sum::<usize>() + self.leaves.1.len() + self.mopp.len()
    }

    /// A block's count, by the name `was` gives it.
    fn count(&self, name: &str) -> u32 {
        match name {
            COLLISION_LEAF_CLUSTERS => self.leaves.0,
            COLLISION_MOPP => self.mopp.len() as u32,
            _ => COLLISION_BLOCKS
                .iter()
                .position(|n| *n == name)
                .and_then(|i| self.bsp.get(i))
                .map_or(0, |b| b.0),
        }
    }

    /// Every byte, in the order [`stage_params`] names them.
    fn joined(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.len());
        for (_, raw) in &self.bsp {
            out.extend_from_slice(raw);
        }
        out.extend_from_slice(&self.leaves.1);
        out.extend_from_slice(&self.mopp);
        out
    }
}

/// One structure's wanted level collision.
#[derive(Clone, Debug)]
pub struct CollisionWant {
    pub tag: TagId,
    pub site: Site,
    /// The target id the Pending row names.
    pub path: String,
    /// The save writes the structure's pathfinding again: the commit lets
    /// the game keep the one it holds.
    pub keep_pathfinding: bool,
    /// What the save writes.
    pub blocks: Arc<Blocks>,
    /// What the file holds, staged again to undo.
    pub file: Arc<Blocks>,
    /// The file's pairs.
    pub file_pairs: Pairs,
}

impl Blocks {
    fn of(b: &LiveBlocks) -> Self {
        Blocks {
            bsp: b.bsp.clone(),
            leaves: b.leaves.clone().unwrap_or_default(),
            mopp: b.mopp.clone().unwrap_or_default(),
        }
    }
}

impl CollisionWant {
    /// The want of a level collision edit: its staged blocks, and the
    /// file's blocks and pairs it was read from.
    pub fn of(edit: &LevelEdit) -> Self {
        Self::live(&LiveCollision::structure(&edit.source, &edit.added.level, false))
    }

    /// The want of a BSP a geometry edit compiled again.
    pub fn live(l: &LiveCollision) -> Self {
        let names = COLLISION_BLOCKS.iter().copied().chain([COLLISION_LEAF_CLUSTERS, COLLISION_MOPP]);
        let file_pairs: Pairs = names.zip(&l.file_pairs).map(|(n, b)| (n, (b.count, b.address))).collect();
        CollisionWant {
            tag: l.tag,
            site: l.site,
            path: l.id.clone(),
            keep_pathfinding: l.pathfinding,
            blocks: Arc::new(Blocks::of(&l.blocks)),
            file: Arc::new(Blocks::of(&l.file)),
            file_pairs,
        }
    }

    fn key(&self) -> Key {
        (self.tag.0, self.site)
    }
}

/// What the game holds for one structure beyond its file.
#[derive(Clone, Debug, PartialEq)]
struct Held {
    /// The target id the Pending row names.
    path: String,
    /// The hash of the blocks last committed; 0 when only the pairs are
    /// known (a mismatch's, adopted by a send-again).
    hash: u64,
    /// The pairs the game holds.
    pairs: Pairs,
    /// The file's blocks, staged again to undo.
    file: Arc<Blocks>,
}

/// A stage the game holds and has not committed.
#[derive(Clone, Debug, PartialEq)]
struct Staged {
    key: Key,
    hash: u64,
    stage: u64,
    activation: bool,
}

/// An `edit.stage.put` buffer being filled for the stage of `(tag, hash)`.
#[derive(Clone, Debug, PartialEq)]
struct Put {
    key: Key,
    hash: u64,
    stage: u64,
    len: usize,
}

/// A request in flight.
#[derive(Debug)]
enum Sent {
    Put {
        id: u64,
        key: Key,
        hash: u64,
    },
    Stage {
        id: u64,
        key: Key,
        hash: u64,
    },
    Commit {
        id: u64,
        key: Key,
        hash: u64,
        was: Pairs,
        file: Arc<Blocks>,
        path: String,
    },
}

impl Sent {
    fn id(&self) -> u64 {
        match self {
            Sent::Put { id, .. } | Sent::Stage { id, .. } | Sent::Commit { id, .. } => *id,
        }
    }

    fn method(&self) -> &'static str {
        match self {
            Sent::Put { .. } => agent_proto::hot::method::EDIT_STAGE_PUT,
            Sent::Stage { .. } => agent_proto::hot::method::EDIT_COLLISION_STAGE,
            Sent::Commit { .. } => agent_proto::hot::method::EDIT_COLLISION_COMMIT,
        }
    }
}

/// Why nothing goes until the documents change or the user sends again.
#[derive(Clone, Debug)]
struct Hold {
    rev: u64,
    why: String,
    conflict: bool,
    /// A mismatch's BSP, the pairs the game said it holds, the file's
    /// blocks and the row's path: adopted when the user sends again.
    holds: Option<Holds>,
}

/// A mismatch's BSP, pairs, file blocks and path.
type Holds = (Key, Pairs, Arc<Blocks>, String);

/// What a failed answer leaves: why, whether it is a conflict, and a
/// mismatch's pairs.
type Problem = (String, bool, Option<Holds>);

/// The collision half of a pairing.
#[derive(Default)]
pub(crate) struct CollisionSync {
    held: BTreeMap<Key, Held>,
    staged: Option<Staged>,
    put: Option<Put>,
    sent: Option<Sent>,
    hold: Option<Hold>,
    next: u64,
    /// The wants at a revision of the documents ([`doc_rev`]), and why
    /// the geometry session's collision cannot be compiled: its tag,
    /// target id and reason.
    wants: (Option<u64>, Arc<Vec<CollisionWant>>, Option<(TagId, String, String)>),
    /// The differences' hash and since when it has held.
    settled: Option<(u64, Instant)>,
    /// A stage waits for [`QUIET`]: the pending refresh runs again each
    /// frame until it goes, though no document revision moves.
    pub(super) due: bool,
}

/// The next request the documents need.
#[derive(Debug, PartialEq)]
pub(crate) enum Step {
    /// Stage `blocks` for `key` (after `edit.stage.put` chunks when large).
    Stage { key: Key, hash: u64, blocks: Arc<Blocks> },
    /// Commit the staged blocks of `key`.
    Commit {
        key: Key,
        hash: u64,
        stage: u64,
        rebuild: bool,
        activate: bool,
        keep_pathfinding: bool,
        was: Pairs,
        file: Arc<Blocks>,
        path: String,
    },
}

/// A BSP that differs: what it wants, and the pairs the game holds.
struct Diff {
    key: Key,
    hash: u64,
    blocks: Arc<Blocks>,
    was: Pairs,
    file: Arc<Blocks>,
    path: String,
    /// The game keeps its pathfinding: a sculpt's, or the file's again.
    keep_pathfinding: bool,
    /// What the game holds then is the file's.
    to_file: bool,
}

impl Diff {
    /// `append` keeps every index: no indexed block may shrink.
    fn rebuild(&self) -> bool {
        INDEXED
            .iter()
            .any(|n| self.blocks.count(n) < self.was.get(n).map_or(0, |p| p.0))
    }
}

impl CollisionSync {
    pub(super) fn busy(&self) -> bool {
        self.sent.is_some()
    }

    pub(super) fn owns(&self, id: u64) -> bool {
        self.sent.as_ref().is_some_and(|s| s.id() == id)
    }

    /// Start again: a new map, epoch or pairing holds the file's
    /// collision.
    pub(super) fn reset(&mut self) {
        *self = CollisionSync {
            next: self.next,
            wants: std::mem::take(&mut self.wants),
            ..CollisionSync::default()
        };
    }

    /// The connection dropped: what was in flight, and every stage, is
    /// gone with it (stages belong to the connection).
    pub(super) fn transport_lost(&mut self) {
        self.sent = None;
        self.staged = None;
        self.put = None;
    }

    /// The user sent again: retry what a refusal held, and commit a
    /// mismatch against the pairs the game said it holds.
    pub(super) fn retry(&mut self) {
        if let Some(Hold {
            holds: Some((key, pairs, file, path)),
            ..
        }) = self.hold.take()
        {
            let held = self.held.entry(key).or_insert(Held {
                path,
                hash: 0,
                pairs: Pairs::new(),
                file,
            });
            held.pairs.extend(pairs);
            held.hash = 0;
        }
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        ID_BASE + self.next
    }

    /// The wants of `app`'s level collision edits and of the geometry
    /// session's collision, converted once per revision. A sculpt of a
    /// structure with a level collision edit too wants the sculpt's.
    fn wants(&mut self, app: &App) -> Arc<Vec<CollisionWant>> {
        let rev = doc_rev(app);
        if self.wants.0 != Some(rev) {
            let mut list: Vec<CollisionWant> = app.modeling.session.collision_boxes()
                .values().map(|edit| CollisionWant::of(edit)).collect();
            let mut refused = None;
            match app.modeling.session.live_collision() {
                Ok(live) => {
                    for l in &live {
                        let w = CollisionWant::live(l);
                        list.retain(|o| o.key() != w.key());
                        list.push(w);
                    }
                }
                Err(e) => {
                    let (target, why) = match &e {
                        geometry_edit::Error::Refused { target, reason } => (target.clone(), reason.clone()),
                        other => ("geometry".to_owned(), other.to_string()),
                    };
                    let tag = app.modeling.session.active.map_or(TagId(0), |t| t.tag);
                    refused = Some((tag, target, why));
                }
            }
            self.wants = (Some(rev), Arc::new(list), refused);
        }
        self.wants.1.clone()
    }

    /// Set the wants for documents at `rev` without converting a
    /// `LevelEdit`: the tests' fakes.
    #[cfg(test)]
    pub(super) fn prime(&mut self, rev: u64, wants: Vec<CollisionWant>) {
        self.wants = (Some(rev), Arc::new(wants), None);
    }

    /// Every BSP whose wanted collision differs from what the game holds.
    fn diffs(&self, wants: &[CollisionWant]) -> Vec<Diff> {
        let by_key: BTreeMap<Key, &CollisionWant> = wants.iter().map(|w| (w.key(), w)).collect();
        let keys: BTreeSet<Key> = by_key.keys().chain(self.held.keys()).copied().collect();
        let mut out = Vec::new();
        for key in keys {
            let held = self.held.get(&key);
            let (blocks, file, was, path, keep) = match (by_key.get(&key), held) {
                (Some(w), Some(h)) => (
                    w.blocks.clone(),
                    w.file.clone(),
                    h.pairs.clone(),
                    w.path.clone(),
                    w.keep_pathfinding,
                ),
                (Some(w), None) => (
                    w.blocks.clone(),
                    w.file.clone(),
                    w.file_pairs.clone(),
                    w.path.clone(),
                    w.keep_pathfinding,
                ),
                (None, Some(h)) => (h.file.clone(), h.file.clone(), h.pairs.clone(), h.path.clone(), true),
                (None, None) => continue,
            };
            let hash = Blocks::hash(&blocks);
            let holds = held.map_or_else(|| Blocks::hash(&file), |h| h.hash);
            if hash == holds {
                continue;
            }
            let to_file = hash == Blocks::hash(&file);
            out.push(Diff {
                key,
                hash,
                blocks,
                was,
                file,
                path,
                keep_pathfinding: keep || to_file,
                to_file,
            });
        }
        out
    }

    /// Whether `diffs` have held still for [`QUIET`] by `now`.
    fn quiet(&mut self, diffs: &[Diff], now: Instant) -> bool {
        let mut h = DefaultHasher::new();
        for d in diffs {
            (d.key, d.hash).hash(&mut h);
        }
        let hash = h.finish();
        match self.settled {
            Some((held, since)) if held == hash => now.duration_since(since) >= QUIET,
            _ => {
                self.settled = Some((hash, now));
                false
            }
        }
    }

    /// The next request: a commit of what the game has staged, else a
    /// stage of the first difference.
    fn step(&self, diffs: &[Diff]) -> Option<Step> {
        let d = diffs.first()?;
        Some(match &self.staged {
            Some(s) if s.key == d.key && s.hash == d.hash => Step::Commit {
                key: d.key,
                hash: d.hash,
                stage: s.stage,
                rebuild: d.rebuild(),
                // Only a structure's bodies are rebuilt by the activation.
                activate: s.activation && d.key.1 == Site::Structure,
                keep_pathfinding: d.keep_pathfinding && d.key.1 == Site::Structure,
                was: d.was.clone(),
                file: d.file.clone(),
                path: d.path.clone(),
            },
            _ => Step::Stage {
                key: d.key,
                hash: d.hash,
                blocks: d.blocks.clone(),
            },
        })
    }
}

/// The documents' revision of everything a collision want reads: the
/// level collision edits and the geometry session.
pub(crate) fn doc_rev(app: &App) -> u64 {
    let mut h = DefaultHasher::new();
    (app.modeling.level_collision_rev, app.modeling.session.rev()).hash(&mut h);
    h.finish()
}

fn tag_name(app: &App, tag: u32) -> String {
    app.tags
        .tag(TagId(tag))
        .map_or_else(|| format!("{tag:#010x}"), |t| t.name.clone())
}

/// The Pending rows: one per BSP that differs, and one under Reload for a
/// geometry collision that does not compile.
fn rows(app: &App, sync: &CollisionSync, diffs: &[Diff]) -> Vec<Value> {
    let activation = sync.staged.as_ref().is_none_or(|s| s.activation);
    let mut out: Vec<Value> = diffs
        .iter()
        .map(|d| {
            let (tag, site) = d.key;
            let mut why = match site {
                Site::Coll { .. } => COLL_NOTE,
                Site::Structure if d.rebuild() => REBUILD_NOTE,
                Site::Structure if activation => APPEND_NOTE,
                Site::Structure => NO_ACTIVATION_NOTE,
            }
            .to_owned();
            let stale = site == Site::Structure && d.keep_pathfinding && !d.to_file;
            if stale {
                why = format!("{why}; {PATHFINDING_NOTE}");
            }
            let path = &d.path;
            let mut row = tag_sync::row(
                "collision",
                json!(format!("{tag:#010x}")),
                path,
                Effect::Now,
                &why,
            );
            let what = match site {
                Site::Structure => "level collision",
                Site::Coll { .. } => "collision BSP",
            };
            row["label"] = json!(format!("{} · {what}", tag_name(app, tag)));
            row["target"] = json!({"target": path});
            if stale {
                row["pathfinding"] = json!("reload");
            }
            row["rebuild"] = json!(d.rebuild());
            if let Some(h) = &sync.hold {
                row["why"] = json!(h.why);
                if h.conflict {
                    row["conflict"] = json!(true);
                    row["resolvable"] = json!(false);
                } else {
                    tag_sync::set_effect(&mut row, Effect::Reload);
                }
            }
            row
        })
        .collect();
    if let Some((tag, target, why)) = &sync.wants.2 {
        out.push(tag_sync::row(
            "collision",
            json!(format!("{:#010x}", tag.0)),
            target,
            Effect::Reload,
            why,
        ));
    }
    out
}

/// The stage request's blocks: base64 inline, or `{stage, at, len}` into
/// the `edit.stage.put` buffer `put`, which holds [`Blocks::joined`].
fn stage_params((tag, site): Key, b: &Blocks, put: Option<u64>) -> Value {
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
    let tag = format!("{tag:#010x}");
    match site {
        Site::Structure => {
            let leaves = json!({"count": b.leaves.0, "bytes": bytes(&b.leaves.1)});
            let mopp = bytes(&b.mopp);
            json!({
                "target": {"structure": tag},
                "blocks": blocks,
                "leaves": leaves,
                "mopp": mopp,
            })
        }
        Site::Coll { region, permutation, bsp } => json!({
            "target": {"coll": {"tag": tag, "region": region, "permutation": permutation, "bsp": bsp}},
            "blocks": blocks,
        }),
    }
}

fn pairs_json(pairs: &Pairs) -> Value {
    Value::Object(
        pairs
            .iter()
            .map(|(n, (count, address))| ((*n).to_owned(), json!({"count": count, "address": address})))
            .collect(),
    )
}

/// `{name: {count, address}}` by `was` name.
fn pairs_of(v: &Value) -> Pairs {
    let mut out = Pairs::new();
    let Some(o) = v.as_object() else {
        return out;
    };
    let names = COLLISION_BLOCKS.iter().copied().chain([COLLISION_LEAF_CLUSTERS, COLLISION_MOPP]);
    for name in names {
        let Some(p) = o.get(name) else { continue };
        let num = |k: &str| p[k].as_u64().and_then(|n| u32::try_from(n).ok());
        if let (Some(c), Some(a)) = (num("count"), num("address")) {
            out.insert(name, (c, a));
        }
    }
    out
}

/// A `MISMATCH`'s `data.pairs` (`[{name, holds: {count, address}}]`).
fn mismatched(data: Option<&Value>) -> Pairs {
    let mut by_name = serde_json::Map::new();
    for p in data.and_then(|d| d["pairs"].as_array()).into_iter().flatten() {
        if let Some(n) = p["name"].as_str() {
            by_name.insert(n.to_owned(), p["holds"].clone());
        }
    }
    pairs_of(&Value::Object(by_name))
}

impl Play {
    /// Pending rows for level collision, pushed onto `pending`, and the
    /// next request. `None` when the editor's map is not the baseline's.
    pub(super) fn collision_pending(&mut self, app: &mut App, pending: &mut Vec<Value>) -> Option<Step> {
        if self.edits.world != Some(app.session.world_rev()) {
            return None;
        }
        app.sync_modeling();
        let rev = doc_rev(app);
        let sync = &mut self.edits.collision;
        if sync.hold.as_ref().is_some_and(|h| h.rev != rev) {
            sync.hold = None;
        }
        let wants = sync.wants(app);
        let diffs = sync.diffs(&wants);
        pending.extend(rows(app, sync, &diffs));
        // A commit of a stage goes at once; a new stage goes once the
        // documents have held still.
        let quiet = sync.quiet(&diffs, Instant::now());
        let step = sync.step(&diffs);
        sync.due = step.is_some() && !quiet;
        step.filter(|s| quiet || matches!(s, Step::Commit { .. }))
    }

    /// Send the next request of `step`: a stage (its large bytes first, in
    /// `edit.stage.put` chunks), or a commit.
    pub(super) fn send_collision(&mut self, step: Step) {
        let (epoch, confirmed) = (self.edits.epoch, self.edits.confirmed);
        let sync = &mut self.edits.collision;
        if sync.busy() || sync.hold.is_some() {
            return;
        }
        let id = sync.id();
        let (method, params) = match step {
            Step::Stage { key, hash, blocks } => {
                let total = blocks.len();
                let put = sync.put.clone().filter(|p| p.key == key && p.hash == hash);
                if total > INLINE_BYTES && put.as_ref().is_none_or(|p| p.len < total) {
                    // The next chunk: a new buffer, or more of this one.
                    let done = put.as_ref().map_or(0, |p| p.len);
                    let joined = blocks.joined();
                    let chunk = &joined[done..(done + INLINE_BYTES).min(total)];
                    let mut params = json!({"bytes": encode_base64(chunk)});
                    match &put {
                        Some(p) => params["stage"] = json!(p.stage),
                        None => sync.put = None,
                    }
                    sync.sent = Some(Sent::Put { id, key, hash });
                    (agent_proto::hot::method::EDIT_STAGE_PUT, params)
                } else {
                    let buffer = put.filter(|_| total > INLINE_BYTES).map(|p| p.stage);
                    let mut params = stage_params(key, &blocks, buffer);
                    params["epoch"] = json!(epoch);
                    params["confirm_peers"] = json!(confirmed);
                    sync.sent = Some(Sent::Stage { id, key, hash });
                    (agent_proto::hot::method::EDIT_COLLISION_STAGE, params)
                }
            }
            Step::Commit {
                key,
                hash,
                stage,
                rebuild,
                activate,
                keep_pathfinding,
                was,
                file,
                path,
            } => {
                let mut params = json!({
                    "epoch": epoch,
                    "confirm_peers": confirmed,
                    "stage": stage,
                    "mode": if rebuild { "rebuild" } else { "append" },
                    "activate": activate,
                    "was": pairs_json(&was),
                });
                if rebuild && keep_pathfinding {
                    params["keep_pathfinding"] = json!(true);
                }
                sync.sent = Some(Sent::Commit {
                    id,
                    key,
                    hash,
                    was,
                    file,
                    path,
                });
                (agent_proto::hot::method::EDIT_COLLISION_COMMIT, params)
            }
        };
        self.call(method, params, Purpose::Edit(id));
    }

    /// The game's answer to a collision request.
    pub(super) fn collision_answer(&mut self, app: &mut App, result: Result<Value, agent_proto::RpcError>) {
        let Some(sent) = self.edits.collision.sent.take() else {
            return;
        };
        let rev = doc_rev(app);
        let same_map = self.edits.world == Some(app.session.world_rev());
        let method = sent.method();
        let sync = &mut self.edits.collision;
        let mut problem: Option<Problem> = None;
        match (sent, result) {
            (Sent::Put { key, hash, .. }, Ok(v)) => match (v["stage"].as_u64(), v["len"].as_u64()) {
                (Some(stage), Some(len)) => {
                    sync.put = Some(Put {
                        key,
                        hash,
                        stage,
                        len: len as usize,
                    })
                }
                _ => problem = Some(("the game returned no stage".to_owned(), false, None)),
            },
            (Sent::Stage { key, hash, .. }, Ok(v)) => {
                // The stage used the buffer up.
                sync.put = None;
                match v["stage"].as_u64() {
                    Some(stage) => {
                        sync.staged = Some(Staged {
                            key,
                            hash,
                            stage,
                            activation: v["activation"].as_bool().unwrap_or(false),
                        });
                    }
                    None => problem = Some(("the game returned no stage".to_owned(), false, None)),
                }
            }
            (
                Sent::Commit {
                    key,
                    hash,
                    mut was,
                    file,
                    path,
                    ..
                },
                Ok(v),
            ) => {
                sync.staged = None;
                if same_map {
                    was.extend(pairs_of(&v["pairs"]));
                    sync.held.insert(key, Held { path, hash, pairs: was, file });
                }
            }
            (sent, Err(e)) => {
                if !matches!(sent, Sent::Commit { .. }) {
                    sync.put = None;
                }
                let conflict = e.code == agent_proto::code::MISMATCH;
                let (why, holds) = match sent {
                    Sent::Commit {
                        key, mut was, file, path, ..
                    } if conflict => {
                        was.extend(mismatched(e.data.as_ref()));
                        (
                            "the game holds other collision pairs; change the edit or send again".to_owned(),
                            Some((key, was, file, path)),
                        )
                    }
                    _ => (
                        e.data
                            .as_ref()
                            .and_then(|d| d["why"].as_str())
                            .map(str::to_owned)
                            .unwrap_or(e.message),
                        None,
                    ),
                };
                // A refused commit's stage may be gone with it (a moved
                // pair, a map change): stage again.
                sync.staged = None;
                problem = Some((why, conflict, holds));
            }
        }
        if let Some((why, conflict, holds)) = problem {
            sync.hold = Some(Hold {
                rev,
                why: why.clone(),
                conflict,
                holds,
            });
            self.feedback.problem(app, format!("{method}: {why}"));
        }
        self.edits.last_diff = None;
        self.next_push = None;
        if std::mem::take(&mut self.edits.restore_after_batch)
            && let Err(why) = self.apply_edits(app, Apply::Restore)
        {
            app.error(why);
        }
    }
}

#[cfg(all(test, unix))]
mod tests;
