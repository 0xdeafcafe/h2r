//! Cluster light (docs/apps/studio/cluster-light.md): Lighting Dynamic's
//! per-cluster record (ambient hemisphere, bounce, up to four lights) read
//! and hand-edited on the paired game through `render.cluster.*`
//! (`agent_proto_render::render_cluster`), and kept a map in
//! `<data root>/environment/<map>.clusters.json`.
//!
//! Nothing here talks to the game. `play::light_tools` asks [`Clusters::next`]
//! once a frame for at most one call and hands its answer to
//! [`Clusters::answer`]; the Light tool (`ui::screens::world::light::room`) and
//! `env.get` / `env.set {clusters}` (`api::environment::clusters`) read and
//! edit the state. Reads run only while the section is drawn or an `env.get`
//! asked ([`Clusters::observe`]), at most once every [`EVERY`]; writes go out
//! one at a time, each naming the revision last read, and only to the game
//! Studio started.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agent_proto::code;
use agent_proto_render::method::{RENDER_CLUSTER_FILE, RENDER_CLUSTER_INFO, RENDER_CLUSTER_OVERRIDE};
use agent_proto_render::{
    CLUSTER_MAX_BOUNCE_SCALE, CLUSTER_MAX_LIGHTS, RenderCluster, RenderClusterFileReply, RenderClusterInfo,
    RenderClusterLightWhy, RenderClusterOverride, RenderClusterOverrideFile, RenderClusterOverrideReply,
};
use serde_json::{Value, json};

/// How often the cluster is read again while it is looked at.
pub const EVERY: Duration = Duration::from_secs(1);
/// How far (world units) the camera moves before the cluster it stands in
/// is asked again sooner than [`EVERY`].
const MOVED: f32 = 0.5;

/// The map's file under the data root: `environment/<map>.clusters.json`,
/// beside the map's time of day (`sky_light::environment::path`).
pub fn path(root: &Path, map: &str) -> PathBuf {
    root.join(sky_light::environment::DIR).join(format!("{map}.clusters.json"))
}

/// Which cluster is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// The cluster the World's camera stands in, followed while shown.
    #[default]
    Camera,
    Index(u32),
}

impl Target {
    pub fn json(self) -> Value {
        match self {
            Self::Camera => json!("camera"),
            Self::Index(i) => json!(i),
        }
    }
}

/// What the pump knows of the game this frame.
#[derive(Debug, Clone, Default)]
pub struct Game<'a> {
    pub paired: bool,
    /// The paired link's id: answers from an earlier link are dropped.
    pub pair: u64,
    /// The game's loaded map, by its last status.
    pub map: Option<&'a str>,
    /// The level open in Studio.
    pub open: Option<&'a str>,
    pub loading: bool,
    /// The link is on the game Studio started.
    pub own: bool,
    /// The game offers `render.cluster.*`.
    pub offered: bool,
    pub dynamic: bool,
    /// The World camera's eye.
    pub eye: [f32; 3],
}

fn check_map(map: &str) -> Result<(), String> {
    if matches!(map, "" | "." | "..") || map.contains(['/', '\\', ':']) || map.chars().any(char::is_control) {
        return Err("Expected a single map name".into());
    }
    Ok(())
}

/// The map the game and Studio both have, or why the section is off.
pub fn gate<'a>(g: &Game<'a>) -> Result<&'a str, String> {
    if !g.paired {
        return Err("Pair a game to see its cluster light".into());
    }
    if g.loading {
        return Err("Waiting for the game's map load".into());
    }
    let Some(map) = g.map.filter(|m| !m.is_empty()) else {
        return Err("The game has no map loaded".into());
    };
    let Some(open) = g.open else {
        return Err("Open the game's level to edit cluster light".into());
    };
    check_map(map)?;
    if open != map {
        return Err(format!("The game has {map} loaded and {open} is open: open the same level"));
    }
    if !g.offered {
        return Err(format!("This game does not offer {RENDER_CLUSTER_INFO}"));
    }
    if !g.dynamic {
        return Err("Select Evolve to see cluster light".into());
    }
    Ok(map)
}

/// The one call in flight.
#[derive(Debug, Clone, PartialEq)]
enum Flight {
    Info,
    File,
    /// `None` clears the cluster's override.
    Set(u32, Option<RenderClusterOverride>),
    Apply(RenderClusterOverrideFile),
}

#[derive(Debug, Default)]
pub struct Clusters {
    /// Set by whoever looks (the section each frame, `env.get`); cleared
    /// once an info read goes out or nothing is left to read.
    pub wanted: bool,
    pub target: Target,
    /// The cluster shown among those the last read found.
    pub chosen: Option<u32>,
    /// The last `render.cluster.info` answer: the clusters at the target.
    pub info: Option<RenderClusterInfo>,
    /// The game's overrides as last read or written.
    pub live: Option<RenderClusterOverrideFile>,
    /// The revision writes name.
    pub revision: Option<u64>,
    /// Edits not yet in the game, by cluster; `None` clears.
    pub pending: BTreeMap<u32, Option<RenderClusterOverride>>,
    /// The map's file as last loaded or saved (`None`: nothing saved).
    pub saved: Option<RenderClusterOverrideFile>,
    /// Why the section shows nothing live.
    pub note: Option<String>,
    /// What the last action said.
    pub said: Option<String>,
    /// Why writes are refused on this game.
    pub read_only: Option<String>,
    scope: Option<(u64, String)>,
    saved_for: Option<String>,
    flight: Option<Flight>,
    stale_info: bool,
    stale_file: bool,
    /// The saved file is put on the game once its overrides are read.
    reapply: bool,
    /// A whole-file apply waiting to go (Load, Reapply, Clear all).
    apply: Option<RenderClusterOverrideFile>,
    asked_eye: Option<[f32; 3]>,
    last_info: Option<Instant>,
    /// No read before this (after a refusal).
    quiet_until: Option<Instant>,
}

impl Clusters {
    /// Marks the state looked at and gives `env.get`'s view of it.
    pub fn observe(&mut self) -> Value {
        self.wanted = true;
        self.json()
    }

    /// The map the state is of, when a game is matched.
    pub fn map(&self) -> Option<&str> {
        self.scope.as_ref().map(|(_, m)| m.as_str())
    }

    /// Turns off with `why`, keeping nothing of the last game but the
    /// target and the saved file.
    pub fn off(&mut self, why: String) {
        if self.scope.is_some() {
            let dropped = self.pending.len();
            let (target, saved, saved_for) = (self.target, self.saved.take(), self.saved_for.take());
            *self = Self { target, saved, saved_for, ..Self::default() };
            if dropped > 0 {
                self.said = Some(format!("{dropped} unsent cluster edits dropped: the game changed"));
            }
        }
        self.flight = None;
        self.wanted = false;
        self.note = Some(why);
    }

    /// Reads the map's saved file once the map changes.
    pub fn sync_saved(&mut self, root: &Path, map: &str) {
        if self.saved_for.as_deref() == Some(map) {
            return;
        }
        self.saved_for = Some(map.to_owned());
        match load(root, map) {
            Ok(f) => self.saved = f,
            Err(why) => {
                self.saved = None;
                self.said = Some(why);
            }
        }
    }

    fn rescope(&mut self, pair: u64, map: &str) {
        if self.scope.as_ref().is_some_and(|(p, m)| *p == pair && m == map) {
            return;
        }
        let (target, saved, saved_for, wanted) = (self.target, self.saved.take(), self.saved_for.take(), self.wanted);
        *self = Self { target, saved, saved_for, wanted, ..Self::default() };
        self.scope = Some((pair, map.to_owned()));
        self.stale_file = true;
        self.stale_info = true;
        // A new game or map starts with the built records: the map's saved
        // edits go back on once its overrides are read.
        self.reapply = self.saved.as_ref().is_some_and(|f| !f.clusters.is_empty());
    }

    /// The one call to make now, if any: its method and params.
    pub fn next(&mut self, g: &Game<'_>, root: &Path, now: Instant) -> Option<(&'static str, Value)> {
        let map = match gate(g) {
            Ok(m) => m,
            Err(why) => {
                self.off(why);
                return None;
            }
        };
        self.sync_saved(root, map);
        self.rescope(g.pair, map);
        self.note = None;
        self.read_only = (!g.own).then(|| "Edits go only to the game ick started: this one is read only".to_owned());
        // A look stays wanted until a read answers it or there is nothing
        // to read.
        if self.flight.is_some() || self.quiet_until.is_some_and(|t| now < t) {
            return None;
        }
        let flight = self.pick(g, self.wanted, now);
        if matches!(flight, None | Some(Flight::Info)) {
            self.wanted = false;
        }
        let flight = flight?;
        let params = match &flight {
            Flight::Info => match self.target {
                Target::Camera => {
                    self.asked_eye = Some(g.eye);
                    json!({"at": g.eye})
                }
                Target::Index(i) => json!({"index": i}),
            },
            Flight::File => json!({"action": "get", "map": map}),
            Flight::Set(i, Some(edit)) => {
                json!({"action": "set", "map": map, "revision": self.revision, "index": i, "override": edit})
            }
            Flight::Set(i, None) => json!({"action": "clear", "map": map, "revision": self.revision, "index": i}),
            Flight::Apply(file) => json!({"action": "apply", "revision": self.revision, "file": file}),
        };
        let method = match flight {
            Flight::Info => {
                self.stale_info = false;
                self.last_info = Some(now);
                RENDER_CLUSTER_INFO
            }
            Flight::File => {
                self.stale_file = false;
                RENDER_CLUSTER_FILE
            }
            Flight::Set(..) => RENDER_CLUSTER_OVERRIDE,
            Flight::Apply(_) => RENDER_CLUSTER_FILE,
        };
        self.flight = Some(flight);
        Some((method, params))
    }

    fn pick(&mut self, g: &Game<'_>, wanted: bool, now: Instant) -> Option<Flight> {
        // A write needs the revision and the game's overrides first.
        let writes = g.own && (self.reapply || self.apply.is_some() || !self.pending.is_empty());
        if self.stale_file && (writes || wanted) {
            return Some(Flight::File);
        }
        if g.own && self.revision.is_some() {
            if let Some(file) = self.apply.take() {
                return Some(Flight::Apply(file));
            }
            if std::mem::take(&mut self.reapply)
                && self.pending.is_empty()
                && let (Some(saved), Some(live)) = (&self.saved, &self.live)
                && saved.clusters != live.clusters
            {
                self.said = Some(format!("Reapplied {} saved cluster edits", saved.clusters.len()));
                return Some(Flight::Apply(saved.clone()));
            }
            if let Some((&i, edit)) = self.pending.iter().next() {
                return Some(Flight::Set(i, edit.clone()));
            }
        }
        if !wanted {
            return None;
        }
        let moved = self.target == Target::Camera
            && self.asked_eye.is_none_or(|a| a.iter().zip(g.eye).map(|(a, b)| (a - b) * (a - b)).sum::<f32>() > MOVED * MOVED);
        let old = self.last_info.is_none_or(|t| now.saturating_duration_since(t) >= EVERY);
        (self.stale_info || old || moved).then_some(Flight::Info)
    }

    /// The answer to the call [`Self::next`] gave. `error` is the code
    /// and message of a refusal.
    pub fn answer(&mut self, pair: u64, result: Result<Value, (i64, String)>, now: Instant) {
        if !self.scope.as_ref().is_some_and(|(p, _)| *p == pair) {
            return;
        }
        let Some(flight) = self.flight.take() else { return };
        let map = self.map().unwrap_or_default().to_owned();
        match (flight, result) {
            (Flight::Info, Ok(v)) => match serde_json::from_value::<RenderClusterInfo>(v) {
                Ok(info) if info.map == map => {
                    if self.revision != Some(info.revision) {
                        // Restore the saved state on a new, untouched set of
                        // this map. A change from another editor is not a rebuild.
                        if self.revision.is_some_and(|old| agent_proto_render::fresh_cluster_set(old, info.revision))
                            && self.read_only.is_none()
                            && self.pending.is_empty()
                            && self.apply.is_none()
                            && self.live == self.saved
                            && self.saved.as_ref().is_some_and(|f| !f.clusters.is_empty())
                        {
                            self.reapply = true;
                        }
                        self.stale_file = true;
                    }
                    self.revision = Some(info.revision);
                    self.chosen = self
                        .chosen
                        .filter(|c| info.clusters.iter().any(|k| k.index == *c))
                        .or(info.clusters.first().map(|k| k.index));
                    self.info = Some(info);
                }
                Ok(info) => self.note = Some(format!("The game answered for {}, not {map}", info.map)),
                Err(e) => self.note = Some(format!("{RENDER_CLUSTER_INFO}: {e}")),
            },
            (Flight::File, Ok(v)) => match serde_json::from_value::<RenderClusterFileReply>(v) {
                Ok(r) if r.file.map == map => {
                    if self.revision.is_some_and(|seen| seen != r.revision) {
                        // A write won the race between the info and file reads.
                        self.reapply = false;
                    }
                    self.revision = Some(r.revision);
                    self.live = Some(r.file);
                }
                Ok(r) => self.note = Some(format!("The game answered for {}, not {map}", r.file.map)),
                Err(e) => self.note = Some(format!("{RENDER_CLUSTER_FILE}: {e}")),
            },
            (Flight::Set(i, sent), Ok(v)) => match serde_json::from_value::<RenderClusterOverrideReply>(v) {
                Ok(r) if r.map != map || r.index != i => self.stale_file = true,
                Ok(r) => {
                    self.revision = Some(r.revision);
                    if self.pending.get(&i) == Some(&sent) {
                        self.pending.remove(&i);
                    }
                    self.note_live(i, r.edit);
                    self.stale_info = true;
                }
                Err(e) => self.note = Some(format!("{RENDER_CLUSTER_OVERRIDE}: {e}")),
            },
            (Flight::Apply(_), Ok(v)) => match serde_json::from_value::<RenderClusterFileReply>(v) {
                Ok(r) if r.file.map != map => self.stale_file = true,
                Ok(r) => {
                    self.revision = Some(r.revision);
                    self.live = Some(r.file);
                    self.stale_info = true;
                }
                Err(e) => self.note = Some(format!("{RENDER_CLUSTER_FILE}: {e}")),
            },
            // A stale revision: read the overrides again, then send again.
            (Flight::Set(..), Err((c, _))) if c == code::MISMATCH => self.stale_file = true,
            (Flight::Apply(_), Err((c, _))) if c == code::MISMATCH => {
                // Retrying a whole-file replace could erase a concurrent
                // edit to an unrelated cluster.
                self.stale_file = true;
                self.stale_info = true;
                self.wanted = true;
                self.said = Some("Cluster edits changed. Review them before applying the file again.".into());
            }
            // No set to write to yet: the edit waits.
            (Flight::Set(..), Err((c, why))) if c == code::UNAVAILABLE => {
                self.note = Some(why);
                self.quiet_until = Some(now + EVERY);
            }
            (Flight::Set(i, sent), Err((_, why))) => {
                if self.pending.get(&i) == Some(&sent) {
                    self.pending.remove(&i);
                }
                self.said = Some(format!("Cluster {i}: {why}"));
            }
            (Flight::Apply(_), Err((_, why))) => self.said = Some(format!("The file was not applied: {why}")),
            (flight, Err((c, why))) => {
                if c == code::UNAVAILABLE {
                    self.info = None;
                }
                // Read again once the quiet ends.
                match flight {
                    Flight::File => self.stale_file = true,
                    _ => self.stale_info = true,
                }
                self.note = Some(why);
                self.quiet_until = Some(now + EVERY);
            }
        }
    }

    fn note_live(&mut self, index: u32, edit: Option<RenderClusterOverride>) {
        if let Some(live) = &mut self.live {
            live.clusters.retain(|(i, _)| *i != index);
            if let Some(e) = &edit {
                live.clusters.push((index, e.clone()));
                live.clusters.sort_by_key(|(i, _)| *i);
            }
        }
        if let Some(c) = self.info.as_mut().and_then(|info| info.clusters.iter_mut().find(|c| c.index == index)) {
            c.edit = edit;
        }
    }

    /// The cluster shown, as last read.
    pub fn shown(&self) -> Option<&RenderCluster> {
        let info = self.info.as_ref()?;
        info.clusters.iter().find(|c| Some(c.index) == self.chosen)
    }

    /// The game's override of cluster `index`, as last read or written.
    pub fn live_of(&self, index: u32) -> Option<&RenderClusterOverride> {
        let from_file = self.live.as_ref().and_then(|f| f.clusters.iter().find(|(i, _)| *i == index).map(|(_, e)| e));
        from_file.or_else(|| {
            let info = self.info.as_ref()?;
            info.clusters.iter().find(|c| c.index == index)?.edit.as_ref()
        })
    }

    /// The override Studio shows for `index`: the pending one, else the
    /// game's.
    pub fn current(&self, index: u32) -> Option<RenderClusterOverride> {
        match self.pending.get(&index) {
            Some(p) => p.clone(),
            None => self.live_of(index).cloned(),
        }
    }

    /// The saved file's override of `index`.
    pub fn source_of(&self, index: u32) -> Option<&RenderClusterOverride> {
        self.saved.as_ref()?.clusters.iter().find(|(i, _)| *i == index).map(|(_, e)| e)
    }

    /// Refuses an edit while no game is matched or on a game Studio did
    /// not start.
    fn writable(&self) -> Result<(), String> {
        if self.scope.is_none() {
            return Err(self.note.clone().unwrap_or_else(|| "No game with this level is paired".into()));
        }
        match &self.read_only {
            Some(why) => Err(why.clone()),
            None => Ok(()),
        }
    }

    /// Replaces cluster `index`'s override (`None`, or one with no part,
    /// clears it); goes to the game at the next frame.
    pub fn put(&mut self, index: u32, edit: Option<RenderClusterOverride>) -> Result<(), String> {
        self.writable()?;
        let edit = edit.filter(|e| *e != RenderClusterOverride::default());
        if let Some(e) = &edit {
            let cluster = self.info.as_ref().and_then(|i| i.clusters.iter().find(|c| c.index == index));
            check(index, e, cluster)?;
        }
        if let Some(count) = self.info.as_ref().map(|i| i.count)
            && index >= count
        {
            return Err(format!("no cluster {index}: the map has {count}"));
        }
        // A second edit can arrive before the first write is acknowledged.
        // Keep the last intent until the matching acknowledgement arrives,
        // even on a quick drag back to the original value.
        let sending = matches!(&self.flight, Some(Flight::Set(i, _)) if *i == index);
        if !sending && !self.replacing() && self.live_of(index) == edit.as_ref() {
            self.pending.remove(&index);
        } else {
            self.pending.insert(index, edit);
        }
        Ok(())
    }

    /// Changes one part of `index`'s override, from what Studio shows.
    pub fn edit(&mut self, index: u32, f: impl FnOnce(&mut RenderClusterOverride)) -> Result<(), String> {
        let mut e = self.current(index).unwrap_or_default();
        f(&mut e);
        self.put(index, Some(e))
    }

    /// Puts the light `id` in cluster `index`'s record or takes it out;
    /// the first change holds the record's lights as they are.
    pub fn toggle_light(&mut self, index: u32, id: u32) -> Result<(), String> {
        let held: Vec<u32> = match self.current(index).and_then(|e| e.lights) {
            Some(l) => l,
            None => self.shown().filter(|c| c.index == index).map(|c| c.lights.iter().map(|l| l.id).collect()).unwrap_or_default(),
        };
        let lights = toggled(&held, id)?;
        self.edit(index, |e| e.lights = Some(lights))
    }

    /// Replaces every override in the game with `file`'s (Load, Reapply;
    /// an empty file clears all).
    pub fn apply_file(&mut self, file: RenderClusterOverrideFile) -> Result<(), String> {
        self.writable()?;
        let map = self.map().unwrap_or_default();
        validate(&file, map, self.info.as_ref().map(|i| i.count))?;
        self.pending.clear();
        self.apply = Some(file);
        Ok(())
    }

    /// The game's overrides with the pending edits over them: what Save
    /// writes.
    pub fn effective(&self) -> Option<RenderClusterOverrideFile> {
        let mut file = self.live.clone()?;
        for (i, edit) in &self.pending {
            file.clusters.retain(|(k, _)| k != i);
            if let Some(e) = edit {
                file.clusters.push((*i, e.clone()));
            }
        }
        file.clusters.sort_by_key(|(i, _)| *i);
        Some(file)
    }

    pub fn replacing(&self) -> bool {
        self.reapply || self.apply.is_some() || matches!(self.flight, Some(Flight::Apply(_)))
    }

    /// Saves [`Self::effective`] as the map's file.
    pub fn save(&mut self, root: &Path) -> Result<PathBuf, String> {
        let map = self.map().ok_or("No game with this level is paired")?.to_owned();
        self.writable()?;
        if self.replacing() || self.stale_file {
            return Err("Wait for the game to confirm the cluster file before saving".into());
        }
        let file = self.effective().ok_or("The game's cluster edits are not read yet")?;
        let to = save(root, &map, &file, self.info.as_ref().map(|i| i.count))?;
        self.saved = Some(file);
        self.saved_for = Some(map);
        Ok(to)
    }

    /// Reads the map's file again and puts it on the game.
    pub fn load(&mut self, root: &Path) -> Result<usize, String> {
        let map = self.map().ok_or("No game with this level is paired")?.to_owned();
        let file = load(root, &map)?.ok_or_else(|| format!("Nothing saved at {}", path(root, &map).display()))?;
        let n = file.clusters.len();
        self.apply_file(file.clone())?;
        self.saved = Some(file);
        self.saved_for = Some(map);
        Ok(n)
    }

    /// Puts the saved file on the game again.
    pub fn reapply(&mut self) -> Result<usize, String> {
        let file = self.saved.clone().ok_or("Nothing is saved for this map")?;
        let n = file.clusters.len();
        self.apply_file(file)?;
        Ok(n)
    }

    /// Clears every override in the game.
    pub fn clear_all(&mut self) -> Result<(), String> {
        let map = self.map().unwrap_or_default().to_owned();
        self.apply_file(RenderClusterOverrideFile { map, clusters: Vec::new() })
    }

    /// Shows `target`, read at the next frame.
    pub fn aim(&mut self, target: Target) {
        if self.target != target {
            self.target = target;
            self.chosen = match target {
                Target::Index(i) => Some(i),
                Target::Camera => None,
            };
        }
        self.stale_info = true;
        self.asked_eye = None;
    }

    /// `env.get`'s `clusters`.
    pub fn json(&self) -> Value {
        let clusters: Vec<Value> = self
            .info
            .iter()
            .flat_map(|i| &i.clusters)
            .map(|c| {
                let mut v = serde_json::to_value(c).unwrap_or(Value::Null);
                v["pending"] = match self.pending.get(&c.index) {
                    None => Value::Null,
                    Some(None) => json!("clear"),
                    Some(Some(e)) => json!(e),
                };
                v["source"] = json!(self.source_of(c.index));
                v["spare_why"] = json!(spare_why(c));
                v
            })
            .collect();
        let pending: Vec<Value> = self.pending.iter().map(|(i, e)| json!([i, e])).collect();
        json!({
            "map": self.map(),
            "revision": self.revision,
            "count": self.info.as_ref().map(|i| i.count),
            "target": self.target.json(),
            "chosen": self.chosen,
            "clusters": clusters,
            "live": self.live.as_ref().map(|f| &f.clusters),
            "pending": pending,
            "saved": self.saved.as_ref().map(|f| &f.clusters),
            "saved_differs": self.differs(),
            "busy": self.flight.is_some() || self.replacing(),
            "read_only": self.read_only,
            "note": self.note,
            "said": self.said,
        })
    }
}

/// Where a part of a cluster's override stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stands {
    /// As built: no override of it anywhere.
    Built,
    /// In the game and the same in the saved file.
    Saved,
    /// In the game, not as saved.
    Live,
    /// Sent or about to be: not in the game yet.
    Pending,
}

impl Clusters {
    /// Where the part `part` of `index`'s override stands.
    pub fn stands<T: PartialEq>(&self, index: u32, part: impl Fn(&RenderClusterOverride) -> Option<T>) -> Stands {
        let live = self.live_of(index).and_then(&part);
        if self.pending.get(&index).is_some_and(|p| p.as_ref().and_then(&part) != live) {
            return Stands::Pending;
        }
        match (live, self.source_of(index).and_then(&part)) {
            (None, None) => Stands::Built,
            (l, s) if l == s => Stands::Saved,
            _ => Stands::Live,
        }
    }

    /// Whether what the game holds, with what is on its way to it, is not
    /// what is saved; `None` until it is read.
    pub fn differs(&self) -> Option<bool> {
        match (&self.saved, self.effective()?) {
            (Some(saved), now) => Some(saved.clusters != now.clusters),
            (None, now) => Some(!now.clusters.is_empty()),
        }
    }
}

/// Why the cluster's spare lights are not in its record.
pub fn spare_why(c: &RenderCluster) -> &'static str {
    if c.edit.as_ref().is_some_and(|e| e.lights.is_some()) || c.lights.iter().any(|l| l.why == RenderClusterLightWhy::Override) {
        "left out by the override"
    } else if c.lights.len() >= CLUSTER_MAX_LIGHTS {
        "weaker than the four held"
    } else {
        "too weak to be chosen"
    }
}

/// `held` with `id` added at the end or taken out.
pub fn toggled(held: &[u32], id: u32) -> Result<Vec<u32>, String> {
    if held.contains(&id) {
        return Ok(held.iter().copied().filter(|l| *l != id).collect());
    }
    if held.len() >= CLUSTER_MAX_LIGHTS {
        return Err(format!("A cluster holds at most {CLUSTER_MAX_LIGHTS} lights: take one out first"));
    }
    let mut out = held.to_vec();
    out.push(id);
    Ok(out)
}

/// Refuses what the game would refuse (`game_render::render_cluster`'s
/// check): a hemisphere below 0 or not finite, a bounce off 0 to 4, more
/// than four lights, a light twice, and, when the cluster is known, a
/// light it cannot take.
pub fn check(index: u32, e: &RenderClusterOverride, cluster: Option<&RenderCluster>) -> Result<(), String> {
    if *e == RenderClusterOverride::default() {
        return Err(format!("cluster {index}: an override sets hemi, bounce or lights"));
    }
    if e.hemi.is_some_and(|h| h.iter().flatten().any(|v| !v.is_finite() || *v < 0.0)) {
        return Err(format!("cluster {index}: ambient colours are finite and at least 0"));
    }
    if e.bounce.is_some_and(|b| !b.is_finite() || !(0.0..=CLUSTER_MAX_BOUNCE_SCALE).contains(&b)) {
        return Err(format!("cluster {index}: the bounce is 0 to {CLUSTER_MAX_BOUNCE_SCALE}"));
    }
    if let Some(lights) = &e.lights {
        if lights.len() > CLUSTER_MAX_LIGHTS {
            return Err(format!("cluster {index}: at most {CLUSTER_MAX_LIGHTS} lights"));
        }
        for (n, id) in lights.iter().enumerate() {
            if lights[..n].contains(id) {
                return Err(format!("cluster {index}: light {id} is named twice"));
            }
            if let Some(c) = cluster
                && !c.lights.iter().chain(&c.spare).any(|l| l.id == *id)
            {
                return Err(format!("cluster {index}: light {id} is not one it can take"));
            }
        }
    }
    Ok(())
}

/// A file fit to keep and apply: this map's, indices ascending, once each,
/// below `count` when known, each override passing [`check`].
pub fn validate(file: &RenderClusterOverrideFile, map: &str, count: Option<u32>) -> Result<(), String> {
    check_map(map)?;
    if file.map != map {
        return Err(format!("the file is for {}, not {map}", file.map));
    }
    for (n, (i, e)) in file.clusters.iter().enumerate() {
        if n > 0 && file.clusters[n - 1].0 >= *i {
            return Err(format!("cluster {i}: indices run ascending, once each"));
        }
        if let Some(count) = count
            && *i >= count
        {
            return Err(format!("no cluster {i}: the map has {count}"));
        }
        check(*i, e, None)?;
    }
    Ok(())
}

/// The map's saved file, checked; `None` when there is none.
pub fn load(root: &Path, map: &str) -> Result<Option<RenderClusterOverrideFile>, String> {
    check_map(map)?;
    let at = path(root, map);
    let text = match std::fs::read_to_string(&at) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", at.display())),
    };
    let file: RenderClusterOverrideFile =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", at.display()))?;
    validate(&file, map, None).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(Some(file))
}

/// Writes `file` as the map's, checked first; an empty file removes it.
pub fn save(root: &Path, map: &str, file: &RenderClusterOverrideFile, count: Option<u32>) -> Result<PathBuf, String> {
    validate(file, map, count)?;
    let at = path(root, map);
    if file.clusters.is_empty() {
        return match std::fs::remove_file(&at) {
            Ok(()) => Ok(at),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(at),
            Err(e) => Err(format!("{}: {e}", at.display())),
        };
    }
    if let Some(dir) = at.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let text = serde_json::to_string_pretty(file).map_err(|e| e.to_string())?;
    content::store::write_atomic(&at, (text + "\n").as_bytes()).map_err(|e| format!("{}: {e}", at.display()))?;
    Ok(at)
}

#[cfg(test)]
mod tests {
    use agent_proto_render::RenderClusterLight;

    use super::*;

    fn game(own: bool) -> Game<'static> {
        Game {
            paired: true,
            pair: 1,
            map: Some("lockout"),
            open: Some("lockout"),
            loading: false,
            own,
            offered: true,
            dynamic: true,
            eye: [0.0; 3],
        }
    }

    fn light(id: u32, why: RenderClusterLightWhy) -> RenderClusterLight {
        RenderClusterLight { id, strength: 1.0, why }
    }

    fn info(revision: u64) -> Value {
        let c = RenderCluster {
            index: 2,
            lights: vec![light(10, RenderClusterLightWhy::Strongest)],
            spare: vec![light(11, RenderClusterLightWhy::Strongest)],
            ..Default::default()
        };
        json!(RenderClusterInfo { map: "lockout".into(), revision, count: 4, clusters: vec![c] })
    }

    fn file(revision: u64, clusters: Value) -> Value {
        json!({"revision": revision, "file": {"map": "lockout", "clusters": clusters}})
    }

    fn root() -> PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = &N;
        let dir = std::env::temp_dir().join(format!(
            "studio-clusters-{}-{}-{:?}",
            std::process::id(),
            n.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Runs the pump until it asks nothing, answering each call by `f`.
    fn drive(s: &mut Clusters, g: &Game<'_>, root: &Path, mut f: impl FnMut(&str, &Value) -> Result<Value, (i64, String)>) -> Vec<(String, Value)> {
        let mut calls = Vec::new();
        let now = Instant::now();
        while let Some((m, p)) = s.next(g, root, now) {
            let r = f(m, &p);
            calls.push((m.to_owned(), p));
            s.answer(g.pair, r, now);
            assert!(calls.len() < 20, "the pump loops: {calls:?}");
        }
        calls
    }

    #[test]
    fn the_gate_names_why_nothing_is_shown() {
        assert_eq!(gate(&game(true)), Ok("lockout"));
        assert!(gate(&Game { open: None, ..game(true) }).is_err());
        for name in ["", ".", "..", "../lockout", "/lockout", r"dir\lockout"] {
            assert!(check_map(name).is_err());
        }
        let other = Game { open: Some("ascension"), ..game(true) };
        assert!(gate(&other).unwrap_err().contains("open the same level"));
        assert!(gate(&Game { loading: true, ..game(true) }).is_err());
        assert!(gate(&Game { dynamic: false, ..game(true) }).unwrap_err().contains("Evolve"));
        assert!(gate(&Game { offered: false, ..game(true) }).is_err());
    }

    #[test]
    fn each_part_says_whether_it_is_built_saved_live_or_pending() {
        let with = |live: Option<f32>, pending: Option<Option<f32>>, saved: Option<f32>| {
            let of = |b: Option<f32>| b.map(|b| RenderClusterOverride { bounce: Some(b), ..Default::default() });
            let file = |b: Option<f32>| RenderClusterOverrideFile { map: "m".into(), clusters: of(b).map(|e| (1, e)).into_iter().collect() };
            let mut c = Clusters { live: Some(file(live)), saved: Some(file(saved)), ..Clusters::default() };
            if let Some(p) = pending {
                c.pending.insert(1, of(p));
            }
            (c.stands(1, |e| e.bounce.map(f32::to_bits)), c.differs())
        };
        assert_eq!(with(None, None, None), (Stands::Built, Some(false)));
        assert_eq!(with(Some(2.0), None, Some(2.0)), (Stands::Saved, Some(false)));
        assert_eq!(with(Some(2.0), None, None), (Stands::Live, Some(true)));
        assert_eq!(with(None, None, Some(2.0)), (Stands::Live, Some(true)), "saved, cleared in the game");
        assert_eq!(with(Some(2.0), Some(Some(3.0)), Some(2.0)), (Stands::Pending, Some(true)));
        assert_eq!(with(Some(2.0), Some(None), Some(2.0)), (Stands::Pending, Some(true)), "a clear on its way");
        assert_eq!(with(Some(2.0), Some(Some(2.0)), Some(2.0)), (Stands::Saved, Some(false)), "pending the same as live");
        assert_eq!(Clusters::default().differs(), None, "nothing is read yet");
    }

    #[test]
    fn nothing_is_read_unless_looked_at() {
        let mut s = Clusters::default();
        let root = root();
        assert!(s.next(&game(true), &root, Instant::now()).is_none(), "no saved edits, nobody looking");
        s.observe();
        let (m, _) = s.next(&game(true), &root, Instant::now()).unwrap();
        assert_eq!(m, RENDER_CLUSTER_FILE, "the overrides first, for their revision");
    }

    #[test]
    fn the_camera_target_asks_at_the_eye_and_follows_it() {
        let mut s = Clusters::default();
        let root = root();
        let mut g = game(true);
        s.wanted = true;
        let calls = drive(&mut s, &g, &root, |m, _| {
            Ok(if m == RENDER_CLUSTER_INFO { info(5) } else { file(5, json!([])) })
        });
        assert_eq!(calls.last().unwrap().1, json!({"at": [0.0, 0.0, 0.0]}));
        assert_eq!(s.chosen, Some(2));
        s.wanted = true;
        assert!(s.next(&g, &root, Instant::now()).is_none(), "read just now, camera still");
        g.eye = [3.0, 0.0, 0.0];
        s.wanted = true;
        assert_eq!(s.next(&g, &root, Instant::now()).unwrap().1, json!({"at": [3.0, 0.0, 0.0]}));
        s.answer(1, Ok(info(5)), Instant::now());
        s.aim(Target::Index(3));
        s.wanted = true;
        assert_eq!(s.next(&g, &root, Instant::now()).unwrap().1, json!({"index": 3}));
    }

    #[test]
    fn an_edit_goes_with_the_revision_and_retries_after_a_stale_one() {
        let mut s = Clusters::default();
        let root = root();
        let g = game(true);
        s.wanted = true;
        drive(&mut s, &g, &root, |m, _| Ok(if m == RENDER_CLUSTER_INFO { info(5) } else { file(5, json!([])) }));
        s.edit(2, |e| e.bounce = Some(2.0)).unwrap();
        assert_eq!(s.current(2).unwrap().bounce, Some(2.0));
        let mut stale = true;
        let calls = drive(&mut s, &g, &root, |m, p| {
            if m == RENDER_CLUSTER_OVERRIDE && std::mem::take(&mut stale) {
                return Err((code::MISMATCH, "revision 5 is stale".into()));
            }
            if m == RENDER_CLUSTER_FILE {
                return Ok(file(6, json!([])));
            }
            Ok(json!({"map": "lockout", "revision": p["revision"].as_u64().unwrap() + 1, "index": 2, "override": p["override"]}))
        });
        let names: Vec<&str> = calls.iter().map(|(m, _)| m.as_str()).collect();
        assert_eq!(names, [RENDER_CLUSTER_OVERRIDE, RENDER_CLUSTER_FILE, RENDER_CLUSTER_OVERRIDE]);
        assert_eq!(calls[0].1["revision"], 5);
        assert_eq!(calls[2].1["revision"], 6);
        assert!(s.pending.is_empty());
        assert_eq!(s.live_of(2).unwrap().bounce, Some(2.0));
        assert_eq!(s.revision, Some(7));
        // Back to as built: a clear.
        s.edit(2, |e| e.bounce = None).unwrap();
        assert_eq!(s.pending.get(&2), Some(&None));
    }

    #[test]
    fn edits_are_checked_and_refused_on_a_game_studio_did_not_start() {
        let mut s = Clusters::default();
        let root = root();
        s.wanted = true;
        drive(&mut s, &game(false), &root, |m, _| Ok(if m == RENDER_CLUSTER_INFO { info(5) } else { file(5, json!([])) }));
        assert!(s.read_only.is_some());
        assert!(s.edit(2, |e| e.bounce = Some(1.0)).is_err());

        let mut s = Clusters::default();
        s.wanted = true;
        drive(&mut s, &game(true), &root, |m, _| Ok(if m == RENDER_CLUSTER_INFO { info(5) } else { file(5, json!([])) }));
        assert!(s.edit(2, |e| e.bounce = Some(4.5)).is_err());
        assert!(s.edit(2, |e| e.hemi = Some([[-1.0, 0.0, 0.0], [0.0; 3]])).is_err());
        assert!(s.edit(2, |e| e.lights = Some(vec![12])).is_err(), "not a candidate");
        assert!(s.put(9, Some(RenderClusterOverride { bounce: Some(1.0), ..Default::default() })).is_err(), "past the count");
        s.toggle_light(2, 11).unwrap();
        assert_eq!(s.current(2).unwrap().lights, Some(vec![10, 11]), "held lights kept, the new one last");
        assert!(toggled(&[1, 2, 3, 4], 5).unwrap_err().contains("at most 4"));
        assert_eq!(toggled(&[1, 2, 3, 4], 2).unwrap(), [1, 3, 4]);
    }

    #[test]
    fn the_saved_file_round_trips_and_goes_back_on_a_new_game() {
        let root = root();
        let edit = RenderClusterOverride { bounce: Some(0.5), ..Default::default() };
        let f = RenderClusterOverrideFile { map: "lockout".into(), clusters: vec![(1, edit.clone())] };
        save(&root, "lockout", &f, Some(4)).unwrap();
        assert_eq!(load(&root, "lockout").unwrap(), Some(f.clone()));
        assert!(load(&root, "ascension").unwrap().is_none());
        assert!(save(&root, "ascension", &f, None).is_err(), "another map's file");
        let bad = RenderClusterOverrideFile { map: "lockout".into(), clusters: vec![(2, edit.clone()), (1, edit.clone())] };
        assert!(validate(&bad, "lockout", None).is_err(), "not ascending");
        std::fs::write(path(&root, "ascension"), r#"{"map":"ascension","clusters":[[0,{"bogus":1}]]}"#).unwrap();
        assert!(load(&root, "ascension").is_err(), "unknown fields refused");

        let mut s = Clusters::default();
        let calls = drive(&mut s, &game(true), &root, |m, p| {
            Ok(match m {
                RENDER_CLUSTER_FILE if p["action"] == "get" => file(5, json!([])),
                _ => json!({"revision": 6, "file": p["file"]}),
            })
        });
        assert_eq!(calls.len(), 2, "read, then reapply without anyone looking: {calls:?}");
        assert_eq!(calls[1].1["file"], json!(f));
        assert_eq!(s.live.as_ref(), Some(&f));
        assert_eq!(s.json()["saved_differs"], false);

        s.clear_all().unwrap();
        drive(&mut s, &game(true), &root, |_, p| Ok(json!({"revision": 7, "file": p["file"]})));
        assert_eq!(s.json()["saved_differs"], true);
        assert_eq!(s.save(&root).unwrap(), path(&root, "lockout"));
        assert!(load(&root, "lockout").unwrap().is_none(), "saving no edits removes the file");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn returning_a_dial_to_its_original_value_while_sending_preserves_the_revert() {
        let mut s = Clusters::default();
        s.rescope(1, "lockout");
        let first = Some(RenderClusterOverride { bounce: Some(2.0), ..Default::default() });
        s.put(2, first.clone()).unwrap();
        s.flight = Some(Flight::Set(2, first));
        s.put(2, None).unwrap();
        s.answer(1, Ok(json!({"map":"lockout","index":2,"revision":2,"override":{"bounce":2.0}})), Instant::now());
        assert_eq!(s.pending.get(&2), Some(&None));
    }

    #[test]
    fn saving_during_a_whole_file_change_cannot_replace_the_saved_file() {
        let mut s = Clusters::default();
        s.rescope(1, "lockout");
        s.stale_file = false;
        s.live = Some(RenderClusterOverrideFile { map: "lockout".into(), clusters: Vec::new() });
        s.clear_all().unwrap();
        assert!(s.save(&root()).is_err());
        assert_eq!(s.json()["busy"], true);
        s.flight = s.apply.take().map(Flight::Apply);
        assert!(s.save(&root()).is_err());
    }

    #[test]
    fn a_fresh_set_restores_the_saved_file_but_a_concurrent_write_wins() {
        use agent_proto_render::cluster_revision;
        let root = root();
        let mut s = Clusters::default();
        s.rescope(1, "lockout");
        s.saved_for = Some("lockout".into());
        s.saved = Some(RenderClusterOverrideFile {
            map: "lockout".into(),
            clusters: vec![(2, RenderClusterOverride { bounce: Some(1.5), ..Default::default() })],
        });
        s.live = s.saved.clone();
        s.revision = Some(cluster_revision(1, 4));
        s.stale_file = false;
        s.observe();
        let new = cluster_revision(2, 0);
        let writes = drive(&mut s, &game(true), &root, |method, p| match method {
            RENDER_CLUSTER_INFO => Ok(info(new)),
            RENDER_CLUSTER_FILE if p["action"] == "get" => Ok(file(new, json!([]))),
            _ => Ok(json!({"revision": new + 1, "file": p["file"]})),
        });
        assert_eq!(writes.last().unwrap().1["action"], "apply");
        assert_eq!(s.saved, s.live);

        s.observe();
        let next = cluster_revision(3, 0);
        let calls = drive(&mut s, &game(true), &root, |method, p| match method {
            RENDER_CLUSTER_INFO => Ok(info(next)),
            _ => {
                assert_eq!(p["action"], "get");
                Ok(file(next + 1, json!([[2, {"bounce": 2.0}]])))
            }
        });
        assert_eq!(calls.len(), 2);
        assert_ne!(s.saved, s.live);
    }

    #[test]
    fn answers_from_another_link_or_map_are_dropped() {
        let root = root();
        let mut s = Clusters::default();
        s.wanted = true;
        let (m, _) = s.next(&game(true), &root, Instant::now()).unwrap();
        assert_eq!(m, RENDER_CLUSTER_FILE);
        s.answer(9, Ok(file(5, json!([[0, {"bounce": 1.0}]]))), Instant::now());
        assert!(s.live.is_none(), "another link's answer");
        let other = Game { map: Some("ascension"), open: Some("ascension"), ..game(true) };
        s.wanted = true;
        let (m, p) = s.next(&other, &root, Instant::now()).expect("a new map is read afresh");
        assert_eq!((m, p["map"].as_str()), (RENDER_CLUSTER_FILE, Some("ascension")));
        s.answer(1, Ok(file(5, json!([]))), Instant::now());
        assert!(s.live.is_none(), "an answer of the last map");
        s.off("gone".into());
        assert_eq!(s.json()["note"], "gone");
    }
}
