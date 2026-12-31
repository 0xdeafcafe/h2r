use std::sync::atomic::{AtomicU64, Ordering};

use super::*;
use crate::app::{TagAction, TagWrite, disc_mark};
use agent_proto::{RpcError, hot::method as hot, sim::SessionView};
use content::disc_mark::Way;
use map::TagId;
use scenario_edit::layout::BLOCKS;
use tag_sync::{Effect, TagBaseline};

#[derive(Clone, Debug, PartialEq)]
pub enum Apply {
    Send,
    Confirm(pair::PeerConfirmation),
    Adopt,
    Revert,
    Keep,
    Restore,
    Take(u32),
    Overwrite(u32),
    Reload,
    Respawn,
}

pub(super) struct Batch {
    id: u64,
    tags: Vec<tag_sync::Write>,
    placements: Vec<sync::Write>,
    /// Block moves go in a batch of their own.
    moves: Vec<tag_sync::BlockMove>,
    /// Regions of BSPs the game has not loaded (`raw` with `bsp` owners).
    regions: Vec<tag_sync::RegionWrite>,
}

const RELOAD_TIMEOUT: Duration = Duration::from_secs(30);
static NEXT_COPY: AtomicU64 = AtomicU64::new(1);

pub(super) struct ReloadCopy {
    id: u64,
    world: u64,
    before_epoch: u64,
    activation: Option<u64>,
    checksum: u32,
    file: PathBuf,
    placements: Baseline,
    tags: TagBaseline,
    pub(super) resume_edits: bool,
    pub(super) check_identity: bool,
    deadline: Instant,
    raw: raw_sync::RawBaseline,
    /// The package that is in the copy.
    with: Option<String>,
}

impl ReloadCopy {
    /// Match the exact activation requested by the host, or a new epoch on older hosts.
    fn reload_complete(&self, app: &App, map: &Value, status_activation: Option<u64>) -> bool {
        let epoch = map["epoch"].as_u64();
        let loaded = match self.activation.zip(status_activation) {
            Some((expected, observed)) => {
                // The map can activate again between the status and identity replies.
                expected == observed
                    && epoch.is_some()
                    && map["at"]["activation"].as_u64().is_none_or(|at| at == expected)
            }
            None => epoch.is_some_and(|epoch| epoch != self.before_epoch),
        };
        self.check_identity
            && loaded
            && map["checksum"].as_u64() == Some(u64::from(self.checksum))
            && self.world == app.session.world_rev()
            && pair::map_match(app, map["name"].as_str()) == MapMatch::Same
    }

    fn acknowledged(&self, app: &App, reply: &Value) -> bool {
        let Some(file) = reply["file"].as_str().map(std::path::Path::new) else {
            return false;
        };
        reply["queued"] == true
            && reply["checksum"].as_u64() == Some(u64::from(self.checksum))
            && pair::map_match(app, reply["map"].as_str()) == MapMatch::Same
            && (file == self.file.as_path()
                || matches!((file.canonicalize(), self.file.canonicalize()), (Ok(a), Ok(b)) if a == b))
    }
}

#[derive(Default)]
pub(super) struct Edits {
    pub next_pair: Option<(Endpoint, pair::Source)>,
    pub own_start: bool,
    pub map_requested: bool,
    pub(super) epoch: Option<u64>,
    loaded: Option<std::sync::Arc<HashSet<TagId>>>,
    /// World, placement, tag, raw and new light revisions, and whether the
    /// diff could send.
    pub(super) last_diff: Option<(u64, u64, u64, u64, u64, bool, bool)>,
    pub(super) checksum: Option<u32>,
    name: Option<String>,
    pub(super) world: Option<u64>,
    session_reason: Option<String>,
    pub peers: Option<u32>,
    pub(super) confirmed: Option<u32>,
    pub(super) journal_ready: bool,
    pub(super) journal_requested: bool,
    /// Walk here pressed while this held launch is checking its first
    /// journal. Discarded with the map, session, or a superseding command.
    pub(super) opening_walk: Option<super::Vec3>,
    reverting: bool,
    pub(super) restore_after_batch: bool,
    /// The epoch whose unbacked map (`edit.batch`'s `unbacked`) was said
    /// in the log: the viewport says it at each batch, the log once.
    unbacked_said: Option<u64>,
    taking: Option<u64>,
    tags: TagBaseline,
    /// The game's loaded BSP and the BSP regions it refused.
    pub(super) bsp: tag_sync::BspLive,
    pub(super) sent: Option<Batch>,
    next: u64,
    conflicts: Vec<Value>,
    refused: issues::Refusals,
    /// Block moves the game refused.
    refused_moves: tag_sync::MoveRefusals,
    /// Geometry and pixels (`raw_sync`).
    pub(super) raw: raw_sync::RawSync,
    /// Level collision (`collision_sync`).
    pub(super) collision: collision_sync::CollisionSync,
}

impl Edits {
    pub(super) fn interrupted_write(&self) -> bool {
        self.sent.is_some()
            || self.raw.busy()
            || self.collision.busy()
            || self.reverting
            || self.restore_after_batch
    }

    pub(super) fn document_changed(&self, app: &App) -> bool {
        self.last_diff.is_none_or(|(world, placements, tags, raw, lights, ..)| {
            world != app.session.world_rev()
                || placements != app.session.markers_rev()
                || tags != app.tags.rev()
                || raw != raw_sync::doc_rev(app)
                || lights != app.play_lights_rev()
        })
    }

    /// Diff the document again on the next frame: the baseline changed
    /// without the document (a placement transaction's receipt).
    pub(super) fn rediff(&mut self) {
        self.last_diff = None;
    }

    pub(super) fn transport_lost(&mut self) {
        self.map_requested = false;
        self.journal_requested = false;
        self.opening_walk = None;
        self.reverting = false;
        self.taking = None;
        self.sent = None;
        self.raw.transport_lost();
        self.collision.transport_lost();
        self.last_diff = None;
    }
}

type Reply = Result<Value, RpcError>;

impl Play {
    pub(super) fn known_tag_epoch(&self) -> Option<u64> {
        if self.reload_copy.is_some() || matches!(self.conn, Conn::Reconnecting { .. }) {
            None
        } else {
            self.edits.loaded.as_ref().and(self.edits.epoch)
        }
    }

    /// Whether a field batch, a raw plan or a collision step waits for the
    /// game's answer: the next diff goes when it comes.
    pub(super) fn edit_in_flight(&self) -> bool {
        self.edits.sent.is_some() || self.edits.raw.busy() || self.edits.collision.busy()
    }

    pub(super) fn retry_refused_fields(&mut self) {
        self.edits.refused = issues::Refusals::default();
        self.edits.refused_moves = Default::default();
        self.edits.bsp.refused.clear();
        self.edits.raw.retry();
        self.edits.collision.retry();
        self.edits.last_diff = None;
    }

    pub fn can_respawn(&self) -> bool {
        self.has_method(agent_proto::sim::method::OBJECT_RESPAWN) && self.objects.can_respawn()
    }

    fn reset_baseline(&mut self, app: &App) {
        let copy = app.pairing.play_copy.is_some_and(|(rev, sum)| {
            rev == app.session.world_rev() && Some(sum) == self.edits.checksum
        });
        let launch = self.launch_baseline.as_ref().filter(|_| copy);
        self.edits.tags = launch.map(|(_, tags, _)| tags.clone()).unwrap_or_default();
        self.edits.raw.reset(launch.map(|(_, _, raw)| raw.clone()).unwrap_or_default());
        self.edits.collision.reset();
        self.baseline = app.loaded_map().zip(app.session.scenario()).map(|(m, s)| {
            (
                m.into(),
                launch
                    .map(|(b, _, _)| b.clone())
                    .unwrap_or_else(|| Baseline::source(s)),
            )
        });
        self.edits.world = Some(app.session.world_rev());
        self.edits.last_diff = None;
    }

    pub(super) fn edit_map(&mut self, app: &mut App, result: Reply) {
        self.edits.map_requested = false;
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                self.session = None;
                // Refused while the game loads its level: asked again at the
                // first status after the load.
                if e.code == agent_proto::code::LOADING {
                    self.edits.session_reason = Some(e.message);
                    return;
                }
                // A busy game left it unanswered: asked again at its next status.
                if super::link::timed_out(&e) {
                    self.edits.session_reason = Some("waiting for the game: it is busy".into());
                    return;
                }
                if e.code == agent_proto::code::UNAVAILABLE
                    && (self.reload_copy.is_some()
                        || (self.waiting == Waiting::Launch && self.pending_spawn.is_some()))
                {
                    // The tag index is unavailable while the game changes maps.
                    self.edits.session_reason = Some(e.message);
                    return;
                }
                if matches!(self.waiting, Waiting::Pair | Waiting::Reload | Waiting::Launch) {
                    self.cancel_reload();
                    app.error(format!("Play: edit.map: {e}"));
                }
                self.edits.session_reason = Some(e.to_string());
                return;
            }
        };
        let epoch = v["epoch"].as_u64();
        let checksum = v["checksum"].as_u64().and_then(|n| u32::try_from(n).ok());
        let name = v["name"].as_str().map(str::to_owned);
        if let Some(copy) = &self.reload_copy
            && !copy.reload_complete(app, &v, self.status_activation)
        {
            // The new epoch and its tag index can become visible on different polls.
            self.session = None;
            return;
        }
        let resume_edits = self.reload_copy.take().map(|copy| {
            self.packed.game = copy.with;
            if self.packed.game.is_some() {
                app.map_reloaded();
            }
            app.pairing.play_copy = Some((copy.world, copy.checksum));
            app.blockout.baked();
            self.launch_baseline = Some((copy.placements, copy.tags, copy.raw));
            self.launched_copy = self.endpoint().cloned().map(|ep| (ep, copy.world, copy.checksum));
            copy.resume_edits
        });
        let reconnecting = matches!(self.conn, Conn::Reconnecting { .. });
        if reconnecting {
            self.conn = Conn::Connected;
            self.retry = None;
        }
        let changed = resume_edits.is_some()
            || (reconnecting && (epoch.is_none() || checksum.is_none()))
            || self.edits.epoch != epoch
            || self.edits.checksum != checksum
            || (self.edits.name != name
                && MapMatch::of(self.edits.name.as_deref(), name.as_deref()) != MapMatch::Same)
            || self.edits.world != Some(app.session.world_rev());
        if reconnecting && changed && self.waiting == Waiting::Launch && self.pending_spawn.is_some() {
            self.abandon_spawn(app, "the loaded map changed before the player could be moved");
        }
        self.scenario_tag = v["scenario"].as_str().map(str::to_owned);
        let bsp = v["bsp"].as_i64().and_then(|n| i16::try_from(n).ok());
        if self.edits.bsp.loaded != bsp {
            // A switch: the regions it refused may take writes now.
            self.edits.bsp = tag_sync::BspLive { loaded: bsp, ..Default::default() };
            self.edits.last_diff = None;
        }
        let session =
            serde_json::from_value::<SessionView>(v["session"].clone()).unwrap_or_default();
        self.session = Some(session.kind);
        self.edits.session_reason = session.kind.writes().err().map(str::to_owned).or_else(|| {
            if session.kind == SessionKind::MpHost && session.peers.is_none() {
                Some("the game cannot verify the multiplayer peer count".into())
            } else {
                (!session.writes).then(|| session.why.unwrap_or_else(|| "game refused edits".into()))
            }
        });
        self.edits.peers = (session.kind == SessionKind::MpHost)
            .then_some(session.peers)
            .flatten()
            .filter(|n| *n > 1);
        if self.edits.confirmed != self.edits.peers {
            self.edits.confirmed = None;
        }
        if !changed && self.edits.session_reason.is_none() && self.edits.peers.is_none()
            && self.objects.waiting_for_permission()
        {
            // A fresh writable session with no remote peers needs no confirmation.
            self.objects.confirm_objects();
        }
        if resume_edits.is_some() {
            self.reset_objects(app);
        }
        if resume_edits.is_some() || epoch != self.edits.epoch {
            self.edits.loaded = None;
        }
        if let Some(ids) = v["loaded"].as_array() {
            self.edits.loaded = Some(std::sync::Arc::new(
                ids.iter()
                    .filter_map(|id| Some(TagId(u32::try_from(id.as_u64()?).ok()?)))
                    .collect(),
            ));
            self.edits.last_diff = None;
        }
        if changed {
            if resume_edits.is_none() {
                self.playtest_consent = false;
            }
            app.sync_tags();
            app.tags.live_datums = None;
            // A game Studio started for this document may report a load or
            // two (and Studio's own world revision) before its journal is
            // read: its start has not settled, so it keeps its edit lease.
            // The play copy's checksum (`map_refusal`) still guards the map.
            if (reconnecting || self.edits.epoch.is_some()) && !self.edits.own_start {
                self.enter_view();
            }
            self.edits.epoch = epoch;
            self.edits.checksum = checksum;
            self.edits.name = name;
            self.edits.sent = None;
            self.edits.taking = None;
            if std::mem::take(&mut self.edits.restore_after_batch) {
                app.error("the map changed while leaving; choose how to leave the current map");
            }
            self.edits.conflicts.clear();
            self.edits.refused = issues::Refusals::default();
            self.edits.refused_moves = Default::default();
            self.edits.bsp.refused.clear();
            self.edits.confirmed = None;
            self.edits.journal_ready = false;
            self.edits.opening_walk = None;
            self.edits.reverting = false;
            app.pairing.journal.clear();
            self.reset_baseline(app);
            self.edits.journal_requested = false;
        }
        // Bots alone are on the other machines, and this game runs them:
        // nobody's copy of the map is left behind, so nothing is asked.
        if session.people == Some(0) && self.edits.confirmed != self.edits.peers {
            self.edits.confirmed = self.edits.peers;
            self.objects.confirm_objects();
        }
        if let Some(epoch) = epoch {
            self.request_journal(epoch);
        }
        if let Some(resume_edits) = resume_edits {
            // The poll that triggered edit.map may still describe the old level.
            self.spawn_after_tick = self.status.as_ref().map_or(0, |s| s.at.ticks + SPAWN_AFTER_TICKS);
            self.status = None;
            self.waiting = Waiting::Launch;
            self.arm_spawn_wait();
            self.edits.own_start = resume_edits;
            self.playtest_consent = true;
        }
        if self.map_refusal(app).is_none() {
            app.tags.live_datums = self.edits.loaded.clone();
        }
        self.settle_edit_access(app);
    }

    fn settle_edit_access(&mut self, app: &App) {
        if self.map_refusal(app).is_some() || self.edits.session_reason.is_some() {
            self.enter_view();
        } else if self.edits.own_start && self.edits.journal_ready {
            self.edits.own_start = false;
            self.live_edits = app.pairing.journal.is_empty();
        }
    }

    pub(super) fn map_refusal(&self, app: &App) -> Option<String> {
        if !self.is_paired() {
            return Some("not paired".into());
        }
        if self.own_game() && self.sandbox_preview {
            return Some("The sandbox build uses a different tag index. Choose Map native in Setup to send live edits.".into());
        }
        if self.own_game() && self.original.is_some() {
            return Some("The game plays the file for the original Xbox. Play makes it again with your changes.".into());
        }
        if self.own_game() && self.package_preview.is_some() {
            return Some("previewing the built package. Start the open level to send live edits.".into());
        }
        if let Err(why) = self.require_method(hot::EDIT_MAP) {
            return Some(why);
        }
        let Some(open) = app.loaded_map() else {
            return Some("no level is open".into());
        };
        match self.map_match(app) {
            MapMatch::Different => return Some(format!("the game runs {}, the editor has {open}", self.map().unwrap_or("?"))),
            MapMatch::Unknown => {
                return Some(match self.game_load() {
                    Some(load) => format!("the game is loading {open} ({})", load.describe()),
                    None => "waiting for the game's map name".into(),
                });
            }
            MapMatch::Same => {}
        }
        match pair::map_match(app, self.edits.name.as_deref()) {
            MapMatch::Different => return Some(format!("the editable tag index is for {}, the editor has {open}",
                self.edits.name.as_deref().unwrap_or("?"))),
            MapMatch::Unknown => return Some("waiting for the game's editable tag index".into()),
            MapMatch::Same => {}
        }
        let expected = app
            .pairing
            .play_copy
            .filter(|(rev, _)| *rev == app.session.world_rev())
            .map(|(_, s)| s)
            .or_else(|| app.session.source_checksum());
        if expected.is_none() || expected != self.edits.checksum {
            return Some("the game runs this level with other changes than the ones open here: press Play to start it from ick".into());
        }
        if self.edits.epoch.is_none()
            || self.edits.world != Some(app.session.world_rev())
            || self.scenario_tag.is_none()
        {
            return Some("waiting for the loaded map".into());
        }
        if let Some(sample) = &app.pairing.shown
            && Some(sample.epoch) != self.edits.epoch
        {
            return Some("waiting for the current map epoch".into());
        }
        self.leaves_with(app)
    }

    /// Why the open map's edits may not go to this game: the map was built
    /// from the player's disc and the game is on another machine
    /// ([`disc_mark`]).
    fn leaves_with(&self, app: &App) -> Option<String> {
        if !disc_mark::on_another_machine(self.endpoint()?, &disc_mark::own_consoles()) {
            return None;
        }
        app.open_map_stays(Way::Lab)
    }

    pub(super) fn edit_refusal(&self, app: &App) -> Option<String> {
        self.map_refusal(app)
            .or_else(|| self.session_refusal(app))
            .or_else(|| self.require_method(hot::EDIT_BATCH).err())
    }

    pub(super) fn session_refusal(&self, app: &App) -> Option<String> {
        self.require_method(hot::EDIT_MAP).err()
            .or_else(|| self.edits.session_reason.clone())
            .or_else(|| self.require_method(hot::EDIT_CHANGES).err())
            .or_else(|| (self.session.is_none()).then(|| "waiting for the session".into()))
            .or_else(|| (!self.edits.journal_ready).then(|| "checking the game journal".into()))
            .or_else(|| {
                (!app.pairing.journal.is_empty())
                    .then(|| "adopt or revert the game journal in Patches".into())
            })
            .or_else(|| {
                self.edits
                    .peers
                    .filter(|n| Some(*n) != self.edits.confirmed)
                    .map(|n| {
                        format!(
                            "confirm host-only edits in Patches ({} other machines)",
                            n - 1
                        )
                    })
            })
            .or_else(|| {
                (app.pairing.leaving || self.edits.reverting)
                    .then(|| "finishing the pairing".into())
            })
    }

    fn request_journal(&mut self, epoch: u64) {
        if !self.edits.journal_ready
            && !self.edits.journal_requested
            && self.has_method(hot::EDIT_CHANGES)
        {
            self.edits.journal_requested = true;
            self.call(hot::EDIT_CHANGES, Value::Null, Purpose::Journal(epoch));
        }
    }

    pub(super) fn edit_journal(&mut self, app: &mut App, epoch: u64, result: Reply) {
        if self.edits.epoch != Some(epoch) {
            return;
        }
        self.edits.journal_requested = false;
        match result {
            Ok(v) if v["changes"].is_array() => {
                app.pairing.journal = v["changes"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .flat_map(|entry| {
                        entry["fields"]
                            .as_array()
                            .map(Vec::as_slice)
                            .unwrap_or_else(|| std::slice::from_ref(entry))
                            .iter()
                    })
                    .filter(|r| r["stale"] != true)
                    .cloned()
                    .collect();
                self.edits.journal_ready = true;
                if !app.pairing.journal.is_empty() {
                    self.enter_view();
                    self.edits.own_start = false;
                }
                // The map may already have answered. Do not wait for the
                // next map poll to finish the same ownership check.
                self.settle_edit_access(app);
            }
            Ok(_) => {
                self.edits.opening_walk = None;
                self.waiting = Waiting::Idle;
                app.error("game returned an unreadable edit journal");
            }
            // A game still standing its level's objects answers late: the
            // journal is asked again, not left unread with the error shown.
            Err(e) if super::link::timed_out(&e) => self.request_journal(epoch),
            Err(e) => {
                self.edits.opening_walk = None;
                self.waiting = Waiting::Idle;
                app.error(format!("edit.changes: {e}"));
            }
        }
    }

    pub(super) fn push_edits(&mut self, app: &mut App) {
        self.refresh_pending(app, self.live_edits);
    }

    pub(super) fn refresh_pending(&mut self, app: &mut App, send: bool) {
        let writable = send && self.reload_copy.is_none() && self.edit_refusal(app).is_none();
        let revisions = (
            app.session.world_rev(),
            app.session.markers_rev(),
            app.tags.rev(),
            raw_sync::doc_rev(app),
            app.play_lights_rev(),
            writable,
            self.package_due(app),
        );
        if self.edits.last_diff.replace(revisions) == Some(revisions) && !self.edits.collision.due {
            return;
        }
        let scenario = app.session.scenario();
        let source;
        let base = if self.edits.world == Some(app.session.world_rev()) {
            self.baseline.as_ref().map(|(_, b)| b)
        } else {
            None
        };
        let mut d = if let Some(s) = scenario {
            let b = match base {
                Some(b) => b,
                None => {
                    source = Baseline::source(s);
                    &source
                }
            };
            sync::diff(b, s)
        } else {
            sync::Diff::default()
        };
        self.reload = d.reload;
        if self.edits.world != Some(app.session.world_rev()) {
            self.edits.refused = issues::Refusals::default();
            self.edits.refused_moves = Default::default();
            self.edits.bsp.refused.clear();
            self.edits.conflicts.clear();
        }
        let empty = TagBaseline::default();
        let (mut tags, regions, mut pending) = tag_sync::diff_live(
            if base.is_some() {
                &self.edits.tags
            } else {
                &empty
            },
            &app.tags,
            &self.edits.bsp,
        );
        let tag = json!(self.scenario_tag);
        for b in &self.reload {
            let mut row = tag_sync::row(
                "scenario",
                tag.clone(),
                &format!("{b:?}"),
                Effect::Reload,
                if super::placed::live(*b).is_some() {
                    "placement layout changed"
                } else {
                    "the game reads these once, as the level loads"
                },
            );
            tag_sync::set_class(&mut row, crate::app::live::Class::Shape);
            row["target"] = json!({"panel": "pending"});
            pending.push(row);
        }
        if app.play_lights_changed() {
            let why = "a new light changed since the play copy was made, and the game reads its tag as the level loads";
            let mut row = tag_sync::row("scenario", tag.clone(), "light_fixtures", Effect::Reload, why);
            row["target"] = json!({"panel": "pending"});
            pending.push(row);
        }
        if app.fog_changed_in_play() {
            let why = "the level's fog changed since the play copy was made, and the game reads it as the level loads";
            let mut row = tag_sync::row("scenario", tag.clone(), "fog", Effect::Reload, why);
            row["target"] = json!({"panel": "pending"});
            pending.push(row);
        }
        if self.package_due(app) {
            let why = "the game has the package as its copy was made, and reads what it gives the level as the level loads";
            let mut row = tag_sync::row("scenario", tag.clone(), &Self::package_due_words(app), Effect::Reload, why);
            row["target"] = json!({"panel": "pending"});
            pending.push(row);
        }
        if app.play_creatures_changed() {
            let why = "a flock changed since the play copy was made, and the game reads them as the level loads";
            let mut row = tag_sync::row("scenario", tag.clone(), "the level's flocks", Effect::Reload, why);
            row["target"] = json!({"panel": "pending"});
            pending.push(row);
        }
        d.writes.retain(|w| {
            let def = scenario_edit::layout::block(w.block).field(w.field);
            let absent = def.is_some_and(|f| f.ty == scenario_edit::FieldType::TagRef)
                && sync::unhex(&w.value)
                    .and_then(|b| Some(u32::from_le_bytes(b.get(4..8)?.try_into().ok()?)))
                    .is_some_and(|d| d != u32::MAX && !app.tags.resident(TagId(d)));
            let mut row = tag_sync::row(
                "scenario",
                tag.clone(),
                &w.path,
                if absent { Effect::Reload } else { Effect::NextSpawn },
                if absent {
                    "reference target is absent from the loaded metadata"
                } else {
                    "shows when the object is made"
                },
            );
            row["target"] = json!({"block": crate::api::block_name(w.block), "index": w.index});
            row["field"] = json!(w.field);
            pending.push(row);
            !absent
        });
        self.edits.refused.hold(&mut pending, &mut tags, &mut d.writes);
        let (mut moves, move_rows) = tag_sync::block_moves(
            if base.is_some() {
                &self.edits.tags
            } else {
                &empty
            },
            &app.tags,
        );
        pending.extend(move_rows);
        self.edits.refused_moves.hold(&mut moves, &mut pending);
        for c in &self.edits.conflicts {
            if let Err(why) = self.check_conflict(app, c) {
                let mut stale = c.clone();
                stale["why"] = json!(why);
                stale["resolvable"] = json!(false);
                tag_sync::set_effect(&mut stale, Effect::Reload);
                stale["target"] = json!({"panel": "pending"});
                pending.push(stale);
                continue;
            }
            let same = |r: &&mut Value| {
                r["doc"] == c["doc"] && r["target"] == c["target"] && r["path"] == c["path"]
            };
            if let Some(row) = pending.iter_mut().find(same) {
                row["at"] = c["at"].clone();
                row["conflict"] = json!(true);
                row["why"] = c["why"].clone();
                row["holds"] = c["holds_bytes"].clone();
            } else {
                pending.push(c.clone());
            }
        }
        let raw = self.raw_pending(app, &mut pending);
        let collision = self.collision_pending(app, &mut pending);
        // The blocks whose layout this frame changed go as placement
        // transactions, not as the reload their layout row asks for.
        let _ = self.own_placements(app);
        self.objects.publish(&mut pending);
        *app.pairing.pending = pending;
        if !writable || self.edits.sent.is_some() || self.edits.raw.busy()
            || self.edits.collision.busy()
            || self.edits.taking.is_some() || !self.edits.conflicts.is_empty()
        {
            return;
        }
        if !moves.is_empty() {
            // Moves go alone: a refusal or a mismatch names them, and the
            // field writes follow on the next diff.
            self.edits.next += 1;
            let id = self.edits.next;
            let wire: Vec<_> = moves.iter().map(tag_sync::BlockMove::wire).collect();
            self.call(
                hot::EDIT_BATCH,
                json!({"epoch":self.edits.epoch,"confirm_peers":self.edits.confirmed,
                    "writes":[],"moves":wire}),
                Purpose::Edit(id),
            );
            self.edits.sent = Some(Batch {
                id,
                tags: Vec::new(),
                placements: Vec::new(),
                moves,
                regions: Vec::new(),
            });
            return;
        }
        let mut writes: Vec<_> = tags.iter().map(tag_sync::Write::wire).collect();
        writes.extend(
            d.writes.iter().map(
                |w| json!({"tag":tag,"group":"scnr","path":w.path,"value":w.value,"was":w.was}),
            ),
        );
        if writes.is_empty() && regions.is_empty() {
            // Geometry and pixels go when no field write is waiting, and
            // level collision when neither is.
            match raw {
                Some(plan) if !plan.is_empty() => self.send_raw(plan),
                _ => {
                    if let Some(step) = collision {
                        self.send_collision(step);
                    }
                }
            }
            return;
        }
        self.edits.next += 1;
        let id = self.edits.next;
        // The loaded BSP's region is guest memory: its runs are writes.
        writes.extend(regions.iter().flat_map(tag_sync::RegionWrite::writes));
        let mut params = json!({"epoch":self.edits.epoch,"confirm_peers":self.edits.confirmed,"writes":writes});
        let raw: Vec<Value> = regions.iter().flat_map(tag_sync::RegionWrite::wire).collect();
        if !raw.is_empty() {
            params["raw"] = json!(raw);
        }
        self.call(hot::EDIT_BATCH, params, Purpose::Edit(id));
        self.edits.sent = Some(Batch {
            id,
            tags,
            placements: d.writes,
            moves: Vec::new(),
            regions,
        });
    }

    pub(super) fn batch_answer(&mut self, app: &mut App, id: u64, result: Reply) {
        if self.edits.sent.as_ref().is_none_or(|batch| batch.id != id) {
            return;
        }
        let batch = self.edits.sent.take().unwrap();
        self.objects.field_answer();
        let playtest = self.waiting == Waiting::Sent;
        if self.edits.world != Some(app.session.world_rev()) {
            self.edits.restore_after_batch = false;
            return;
        }
        let runs = |loaded: bool| -> usize {
            batch.regions.iter().filter(|r| r.loaded == loaded).map(|r| r.runs.len()).sum()
        };
        let (written, runs) = (runs(true), runs(false));
        let refuse_regions = |bsp: &mut tag_sync::BspLive, why: &str| {
            for r in &batch.regions {
                bsp.refused.insert(r.space.file_offset, why.to_owned());
            }
        };
        match result {
            Ok(v)
                if v["applied"].as_u64()
                    == Some((batch.tags.len() + batch.placements.len() + written) as u64)
                    && v["moves"].as_array().map_or(0, Vec::len) == batch.moves.len()
                    && v["raw"].as_array().map_or(0, Vec::len) == runs =>
            {
                if let Some(why) = v["unbacked"].as_str() {
                    self.unbacked(app, why);
                }
                self.edits.tags.moved(&batch.moves, &v);
                for w in batch.tags {
                    self.edits.tags.wrote(w.at, &w.value);
                }
                for r in batch.regions {
                    self.edits.tags.took_bsp(r.space, r.patches);
                }
                if let Some((_, base)) = &mut self.baseline {
                    for w in batch.placements {
                        base.wrote(&w);
                    }
                }
                if playtest {
                    self.playtest_consent = true;
                    self.finish_playtest(app);
                }
            }
            Err(e) if e.code == agent_proto::code::MISMATCH && batch.moves.is_empty() => {
                self.waiting = Waiting::Idle;
                if e.data.as_ref().is_some_and(|d| d["raw"].as_array().is_some_and(|a| !a.is_empty())) {
                    refuse_regions(&mut self.edits.bsp, "the game's file holds other bytes in this BSP region");
                }
                let message = e.message;
                self.edits.conflicts = e
                    .data
                    .and_then(|d| d["fields"].as_array().cloned())
                    .unwrap_or_default();
                // A loaded BSP's run the game holds other bytes for: the
                // region waits under Reload with the reason, as a refused
                // region does.
                self.edits.conflicts.retain(|c| {
                    let Some(at) = c["at"].as_u64() else { return true };
                    let Some(r) = batch.regions.iter().find(|r| {
                        r.loaded
                            && r.runs.iter().any(|(o, b, _)| {
                                let start = u64::from(r.space.virtual_base + o);
                                (start..start + b.len() as u64).contains(&at)
                            })
                    }) else {
                        return true;
                    };
                    self.edits.bsp.refused.insert(
                        r.space.file_offset,
                        "the game holds other bytes in the loaded BSP".into(),
                    );
                    false
                });
                for c in &mut self.edits.conflicts {
                    c["conflict"] = json!(true);
                    c["why"] = json!(message);
                    if let Some(w) = batch
                        .tags
                        .iter()
                        .find(|w| Some(u64::from(w.at)) == c["at"].as_u64())
                    {
                        c["path"] = json!(w.path);
                        c["tag"] = json!(w.tag.0);
                        c["doc"] = json!("tags");
                        tag_sync::set_effect(c, w.effect);
                        // The conflict belongs to the field that was sent. Pending may
                        // already describe a different field at the same address.
                        c["target"] = json!({"tag": w.tag.0, "path": w.nav_path});
                    } else {
                        c["doc"] = json!("scenario");
                        tag_sync::set_effect(c, Effect::NextSpawn);
                        if let Some(w) = batch.placements.iter().find(|w| c["path"] == w.path.as_str()) {
                            c["target"] = json!({"block": crate::api::block_name(w.block), "index": w.index});
                            c["field"] = json!(w.field);
                        }
                    }
                }
                if !playtest && self.edits.conflicts.is_empty() {
                    self.enter_view();
                }
                self.feedback.problem(app, "the game changed a field; resolve it in Patches".into());
            }
            other => {
                self.waiting = Waiting::Idle;
                if other.is_ok() && !playtest {
                    // An incomplete success receipt doesn't establish which writes landed.
                    self.enter_view();
                }
                let why = other.err().map_or_else(
                    || "incomplete acknowledgement".to_owned(),
                    |e| e.data.as_ref().and_then(|data| data["why"].as_str())
                        .map(str::to_owned).unwrap_or(e.message),
                );
                if batch.moves.is_empty() {
                    self.edits.refused.record(&batch.tags, &batch.placements, &why);
                    refuse_regions(&mut self.edits.bsp, &why);
                } else {
                    self.edits.refused_moves.record(&batch.moves, &why);
                }
                self.feedback.problem(app, format!("edit.batch: {why}"));
            }
        }
        self.edits.last_diff = None;
        self.next_push = None;
        if std::mem::take(&mut self.edits.restore_after_batch)
            && let Err(why) = self.apply_edits(app, Apply::Restore)
        {
            app.error(why);
        }
    }

    /// The game took a batch on a map whose file holds no metadata edits
    /// (`edit.batch`'s `unbacked`): its world does not redraw shader or
    /// field edits. Said in the viewport at each batch, in the log once a
    /// map load (docs/apps/studio/realtime-edits.md, "The edit overlay").
    fn unbacked(&mut self, app: &mut App, why: &str) {
        let text = unbacked_text(why);
        if self.edits.unbacked_said.is_some() && self.edits.unbacked_said == self.edits.epoch {
            self.feedback.toast(text, true, std::time::Instant::now());
        } else {
            self.edits.unbacked_said = self.edits.epoch;
            self.feedback.problem(app, text);
        }
    }

    fn finish_leave(&mut self, app: &mut App) {
        let next = self.edits.next_pair.take();
        self.unpair(app);
        if let Some((endpoint, source)) = next {
            self.request_pair(app, endpoint, source);
        }
    }

    pub(super) fn request_leave(&mut self, app: &mut App) {
        if self.is_paired() {
            self.enter_view();
            app.pairing.leaving = true;
        } else {
            self.unpair(app);
        }
    }

    pub(super) fn reverted(&mut self, app: &mut App, leave: bool, epoch: u64, result: Reply) {
        if Some(epoch) != self.edits.epoch {
            return;
        }
        self.edits.reverting = false;
        match result {
            Err(e) => self.feedback.problem(app, format!("edit.revert: {e}")),
            Ok(v) => {
                if v["dropped"].as_array().is_some_and(|a| !a.is_empty()) {
                    app.error(
                        "the game changed some journalled bytes; edit.revert left those alone",
                    );
                }
                if leave {
                    self.finish_leave(app);
                    return;
                }
                if self.edits.world != Some(app.session.world_rev()) {
                    return;
                }
                for row in ["reverted", "dropped"]
                    .iter()
                    .filter_map(|key| v[*key].as_array())
                    .flatten()
                {
                    if row["holds_bytes"].is_string()
                        && let Err(why) = self.accept_game_bytes(app, row, false)
                    {
                        app.error(format!("edit.revert: {why}"));
                    }
                }
                self.edits.conflicts.clear();
                self.edits.refused = issues::Refusals::default();
                self.edits.refused_moves = Default::default();
                self.edits.bsp.refused.clear();
                self.edits.raw.reverted();
                self.edits.last_diff = None;
                self.next_push = None;
                app.pairing.journal.clear();
                self.edits.journal_ready = false;
                self.request_journal(epoch);
            }
        }
    }

    pub(super) fn peer_confirmation(&self) -> Option<pair::PeerConfirmation> {
        if !self.is_paired()
            || self.session != Some(SessionKind::MpHost)
            || self.edits.session_reason.is_some()
        {
            return None;
        }
        Some(pair::PeerConfirmation {
            pairing: self.pairing_id,
            epoch: self.edits.epoch?,
            peers: self.edits.peers?,
        })
    }

    /// The drawer follows the same host and session rules as Apply.
    pub(super) fn play_copy_refusal(&self, app: &App) -> Option<String> {
        if let Some(why) = self.map_refusal(app).or_else(|| self.session_refusal(app)) {
            return Some(why);
        }
        if self.edits.sent.is_some() || self.edits.raw.busy() || self.edits.collision.busy() {
            return Some("Wait for the game to finish applying edits".into());
        }
        match playtest::Reload::route(self.has_method(agent_proto::sim::method::MAP_RELOAD), self.own_game()) {
            playtest::Reload::Manual => Some("Save and load this level in the game".into()),
            playtest::Reload::Method if self.edits.epoch.is_none() => Some("Wait for the game to identify the loaded level".into()),
            playtest::Reload::Method if self.paused => self.controls().resume.map(str::to_owned),
            _ => None,
        }
    }

    pub fn apply_edits(&mut self, app: &mut App, action: Apply) -> Result<(), String> {
        if let Apply::Confirm(scope) = action {
            if self.peer_confirmation() != Some(scope) {
                return Err("the paired host, map epoch or peer count changed".into());
            }
            self.edits.confirmed = Some(scope.peers);
            self.objects.confirm_objects();
            self.next_push = None;
            return Ok(());
        }
        if action == Apply::Keep {
            self.finish_leave(app);
            return Ok(());
        }
        if matches!(action, Apply::Revert | Apply::Restore) {
            self.require_method(hot::EDIT_REVERT)?;
        }
        if action == Apply::Restore && self.is_paired() {
            self.request_leave(app);
            self.edits.taking = None;
            if self.edits.sent.is_some() || self.edits.raw.busy() || self.edits.collision.busy() {
                self.edits.restore_after_batch = true;
                return Ok(());
            }
        }
        if let Some(why) = self.map_refusal(app) {
            return Err(why);
        }
        if self.edits.sent.is_some()
            || self.edits.raw.busy()
            || self.edits.collision.busy()
            || self.edits.reverting
            || self.edits.taking.is_some()
        {
            return Err("waiting for the game to acknowledge the previous write".into());
        }
        match action {
            Apply::Take(at) | Apply::Overwrite(at) => {
                if matches!(action, Apply::Overwrite(_))
                    && let Some(why) = self.edit_refusal(app)
                {
                    return Err(why);
                }
                let i = self
                    .edits
                    .conflicts
                    .iter()
                    .position(|c| c["at"].as_u64() == Some(u64::from(at)))
                    .ok_or("no conflict at this address")?;
                let c = self.edits.conflicts[i].clone();
                self.check_conflict(app, &c)?;
                if action == Apply::Take(at) {
                    let len = observed_bytes(&c)?.len();
                    let epoch = self.edits.epoch.unwrap();
                    let (method, params) = if c["doc"] == "scenario" {
                        (
                            hot::EDIT_GET,
                            json!({"epoch":epoch,"tag":self.scenario_tag,"group":"scnr","path":c["path"]}),
                        )
                    } else {
                        (hot::EDIT_READ, json!({"epoch":epoch,"at":at,"len":len}))
                    };
                    self.require_method(method)?;
                    self.edits.next += 1;
                    let id = self.edits.next;
                    self.edits.taking = Some(id);
                    self.call(method, params, Purpose::Take { id, at });
                    return Ok(());
                }
                self.accept_game_bytes(app, &c, false)?;
                self.live_edits = true;
                self.edits.conflicts.remove(i);
            }
            Apply::Adopt => {
                let before = (self.baseline.clone(), self.edits.tags.clone());
                for c in app.pairing.journal.clone() {
                    if let Err(e) = self.accept_game_bytes(app, &c, false) {
                        (self.baseline, self.edits.tags) = before;
                        return Err(e);
                    }
                }
                app.pairing.journal.clear();
            }
            Apply::Revert | Apply::Restore => {
                if let Some(why) = &self.edits.session_reason {
                    return Err(why.clone());
                }
                self.enter_view();
                self.edits.reverting = true;
                let epoch = self.edits.epoch.unwrap();
                self.call(
                    hot::EDIT_REVERT,
                    json!({"epoch":epoch,"confirm_peers":self.edits.confirmed}),
                    Purpose::Revert {
                        leave: action == Apply::Restore,
                        epoch,
                    },
                );
            }
            Apply::Send => {
                if let Some(why) = self.edit_refusal(app) {
                    return Err(why);
                }
                self.retry_refused_fields();
                if let Some(copy) = &mut self.reload_copy {
                    copy.resume_edits = true;
                }
                self.live_edits = true;
            }
            Apply::Reload | Apply::Respawn => {
                if self.waiting == Waiting::Reload {
                    return Err("waiting for the requested map to load".into());
                }
                if let Some(why) = self.session_refusal(app) {
                    return Err(why);
                }
                if !self.live_edits {
                    return Err("View mode".into());
                }
                if action == Apply::Respawn {
                    self.require_method(agent_proto::sim::method::OBJECT_RESPAWN)?;
                    let sent = self.respawn_definitions(app)?;
                    if let Err(why) = self.respawn_objects(app)
                        && sent == 0
                    {
                        return Err(why);
                    }
                } else {
                    self.remember_place(app);
                    let route = playtest::Reload::route(
                        self.has_method(agent_proto::sim::method::MAP_RELOAD),
                        self.own_game(),
                    );
                    self.reload_for_play(app, route)?;
                    // The map is read again with the packages as they are.
                    app.map_reloaded();
                }
            }
            Apply::Keep | Apply::Confirm(_) => unreachable!(),
        }
        self.edits.last_diff = None;
        self.next_push = None;
        Ok(())
    }

    pub(super) fn cancel_reload(&mut self) {
        self.reload_copy = None;
        self.pending_spawn = None;
        self.spawn_deadline = None;
        self.reload_at_rest = false;
        self.waiting = Waiting::Idle;
    }

    pub(super) fn expire_reload(&mut self, app: &mut App, now: Instant) {
        if self.reload_copy.as_ref().is_some_and(|copy| now >= copy.deadline) {
            self.cancel_reload();
            self.reload_why = None;
            // Require another identity poll before a write to the current game.
            self.session = None;
            app.error("Play: timed out waiting for the game to load the requested map copy");
        }
    }

    pub(super) fn reload_answer(&mut self, app: &mut App, id: u64, result: Reply) {
        let Some(copy) = self.reload_copy.as_mut().filter(|copy| copy.id == id) else {
            return;
        };
        match result {
            Ok(v) if copy.acknowledged(app, &v) => {
                copy.activation = v["activation"].as_u64();
                copy.check_identity = true;
            }
            Err(e) if e.code == agent_proto::sim::REFUSED => {
                let why = e.data.as_ref().and_then(|v| v["why"].as_str()).unwrap_or(&e.message);
                let destination = self.pending_spawn;
                let resume_edits = copy.resume_edits;
                let at_rest = std::mem::take(&mut self.reload_at_rest);
                self.cancel_reload();
                if self.own_game() {
                    app.info(format!("map.reload: {why}; relaunching the game"));
                    // The game that takes over from one at rest is at rest.
                    app.pairing.hold_next = at_rest;
                    let destination = destination.filter(|_| !at_rest);
                    let relaunched = self.relaunch_copy(app, destination, resume_edits);
                    app.pairing.hold_next = false;
                    if let Err(why) = relaunched {
                        app.error(format!("Play: {why}"));
                    }
                } else {
                    self.reload_why = None;
                    self.feedback.problem(app, format!("map.reload: {why}. Save the map and load it in the game."));
                }
            }
            other => {
                let why = match other {
                    Ok(v) if v["queued"] == false => "the game did not queue the reload".into(),
                    Ok(_) => "the game did not acknowledge the requested map copy".into(),
                    Err(e) => e.to_string(),
                };
                self.cancel_reload();
                self.reload_why = None;
                self.feedback.problem(app, format!("map.reload: {why}"));
            }
        }
    }

    fn relaunch_copy(
        &mut self,
        app: &mut App,
        destination: Option<Destination>,
        resume_edits: bool,
    ) -> Result<(), String> {
        self.launch_copy(app)?;
        self.pending_spawn = destination;
        self.live_edits = resume_edits;
        self.edits.own_start = resume_edits;
        Ok(())
    }

    pub(super) fn reload_for_play(
        &mut self,
        app: &mut App,
        route: playtest::Reload,
    ) -> Result<(), String> {
        if self.own_game() && self.sandbox_preview {
            return Err("Choose Map native in Setup to reload with edits".into());
        }
        if route == playtest::Reload::Manual {
            return Err(playtest::MANUAL_RELOAD.into());
        }
        if route == playtest::Reload::Relaunch {
            let destination = self.destination(app);
            self.reload_why = Some((reload_what(&app.pairing.pending), Instant::now()));
            return self.relaunch_copy(app, destination, self.live_edits);
        }
        self.require_method(agent_proto::sim::method::MAP_RELOAD)?;
        if self.paused && let Some(why) = self.controls().resume {
            return Err(why.into());
        }
        // What the copy holds of the geometry, taken before the save.
        let raw = raw_sync::RawBaseline::of_copy(app);
        let before_epoch = self.edits.epoch.ok_or("waiting for the loaded map epoch")?;
        let id = NEXT_COPY.fetch_add(1, Ordering::Relaxed);
        let dir = launch::scratch().join(format!("reload-{id}"));
        self.packed.next = None;
        let level = app.loaded_map().ok_or("open a level first")?.to_owned();
        let file = match self.take_built_file(app, &level, &dir)? {
            Some(file) => file,
            None => {
                app.sync_play_tags();
                let file = launch::write_copy(&app.session, &level, &dir)?;
                // A reload's copy is exact too: the 3D sky's copied tags (its
                // donor sky and far models, in the map's package) are applied
                // to it.
                if let Some(document) = app.session.map_name().map(crate::play::look::bare) {
                    app.sky_takes_into(&file, &document)?;
                    app.brought_to_play(&file, &document);
                    app.fog_to_play(&file, &document);
                }
                self.package_into(app, &file)?;
                file
            }
        };
        let saved = scenario_edit::MapSource::file(file.clone())
            .open()
            .map_err(|e| e.to_string())?;
        app.light_play_copy(&app.data_root(), &file);
        self.objects.cancel_unsent();
        // The reload's load is not shown: the World keeps Studio's frame
        // until the reloaded level is up and, when Studio places the view,
        // the editor camera is back in it (`world_cut`).
        self.world_cut.reload(self.places_view(app));
        self.reload_why = Some((reload_what(&app.pairing.pending), Instant::now()));
        let scenario = app.session.scenario().ok_or("open a level first")?;
        self.reload_copy = Some(ReloadCopy {
            id,
            world: app.session.world_rev(),
            before_epoch,
            activation: None,
            checksum: saved.header().checksum,
            file: file.clone(),
            placements: Baseline::of(scenario),
            tags: TagBaseline::of(&app.tags),
            resume_edits: self.live_edits,
            check_identity: false,
            deadline: Instant::now() + RELOAD_TIMEOUT,
            raw,
            with: self.packed.next.take(),
        });
        self.play_world = app.session.world_rev();
        self.pending_spawn = self.destination(app);
        self.waiting = Waiting::Reload;
        if self.paused {
            self.resume();
        }
        // A machine snapshot cannot hold a copy loaded this way.
        self.own_reloaded |= self.own_game();
        self.call(
            agent_proto::sim::method::MAP_RELOAD,
            json!({"file": file, "confirm_peers": self.edits.confirmed}),
            Purpose::Reload(id),
        );
        app.play_copy_made();
        Ok(())
    }

    fn check_conflict(&self, app: &App, field: &Value) -> Result<(), &'static str> {
        if field["doc"] == "scenario" {
            let block = crate::api::P(&field["target"]).block().ok();
            if let (Some((_, base)), Some(scenario), Some(block)) =
                (&self.baseline, app.session.scenario(), block)
                && base.layout_matches(scenario, block)
            {
                return Ok(());
            }
            return Err("reload the changed placement block first");
        }
        tag_sync::check_conflict_path(&app.tags, field)
    }

    pub(super) fn take_answer(&mut self, app: &mut App, id: u64, at: u32, result: Reply) {
        if self.edits.taking != Some(id) {
            return;
        }
        self.edits.taking = None;
        let outcome: Result<(), String> = (|| {
            if let Some(why) = self.map_refusal(app) {
                return Err(why);
            }
            let i = self
                .edits
                .conflicts
                .iter()
                .position(|c| c["at"].as_u64() == Some(u64::from(at)))
                .ok_or("the conflict has expired")?;
            let mut field = self.edits.conflicts[i].clone();
            self.check_conflict(app, &field)?;
            let reply = result.map_err(|e| e.to_string())?;
            let len = observed_bytes(&field)?.len();
            field["holds_bytes"] = if field["doc"] == "scenario" {
                reply["value"].clone()
            } else {
                reply["holds_bytes"].clone()
            };
            let received = field["holds_bytes"].as_str().and_then(sync::unhex);
            if game_address(&reply)? != at || received.as_ref().map(Vec::len) != Some(len) {
                return Err("the game returned a different field".into());
            }
            self.accept_game_bytes(app, &field, true)?;
            self.edits.conflicts.remove(i);
            self.edits.last_diff = None;
            self.next_push = None;
            Ok(())
        })();
        if let Err(why) = outcome {
            self.feedback.problem(app, format!("take the game's value: {why}"));
        }
    }

    fn accept_game_bytes(&mut self, app: &mut App, c: &Value, take: bool) -> Result<(), String> {
        let at = game_address(c)?;
        let bytes = observed_bytes(c)?;
        let scenario = app.session.scenario().ok_or("no open scenario")?;
        // A grown block in a Play copy can live at a different address from
        // the open document. Its scenario path still names the original slot.
        let scenario_row = c["doc"] == "scenario"
            || c["tag"]
                .as_str()
                .is_some_and(|tag| Some(tag) == self.scenario_tag.as_deref());
        if scenario_row
            && let Some(path) = c["path"].as_str()
            && let Some((_, tail)) = path.split_once('[')
            && let Some((index, _)) = tail.split_once(']')
            && let Ok(index) = index.parse::<usize>()
        {
            for b in BLOCKS {
                let Some(f) = b.fields.iter().find(|f| {
                    f.ty.size() as usize == bytes.len() && sync::path(b.kind, index, f) == path
                }) else {
                    continue;
                };
                let (_, base) = self.baseline.as_mut().ok_or("no placement baseline")?;
                if take {
                    if !base.layout_matches(scenario, b.kind) {
                        return Err("reload the changed placement block first".into());
                    }
                    let value = scenario
                        .block(b.kind)
                        .field_value(index, f, &bytes)
                        .ok_or("the placement no longer exists")?;
                    app.session
                        .apply(scenario_edit::Command::set(b.kind, index, f.name, value))
                        .map_err(|e| e.to_string())?;
                }
                base.wrote(&sync::Write {
                    block: b.kind,
                    index,
                    field: f.name,
                    path: path.to_owned(),
                    was: String::new(),
                    value: sync::hex(&bytes),
                });
                return Ok(());
            }
        }
        if c["doc"] == "scenario" {
            return Err("the game returned an unknown placement field".into());
        }
        let mut covered = Vec::new();
        if !take
            && c["doc"] != "tags"
            && let Some((_, base)) = &mut self.baseline
        {
            covered = base.observe(scenario, at, &bytes);
            if covered.first() == Some(&(0..bytes.len())) {
                return Ok(());
            }
        }
        app.sync_tags();
        tag_sync::check_conflict_path(&app.tags, c)?;
        let entry = app
            .tags
            .tags()
            .iter()
            .find(|t| {
                (c["doc"] != "tags" || c["tag"] == t.id.0)
                    && at >= t.address
                    && u64::from(at) + bytes.len() as u64
                        <= u64::from(t.address) + u64::from(t.size)
            })
            .ok_or("address outside the document's tags")?;
        if take {
            let tag: TagId = entry.id;
            let write = TagWrite {
                tag,
                address: at,
                bytes: bytes.clone(),
                label: "take the game's value".into(),
                merge: None,
            };
            app.run_map_tag(TagAction::Write(write));
            if app.tags.read_metadata(at, bytes.len() as u32).as_ref() != Some(&bytes) {
                return Err("the document refused the game value".into());
            }
        }
        let mut start = 0;
        for range in covered {
            if start < range.start {
                self.edits
                    .tags
                    .wrote(at + start as u32, &bytes[start..range.start]);
            }
            start = start.max(range.end);
        }
        if start < bytes.len() {
            self.edits.tags.wrote(at + start as u32, &bytes[start..]);
        }
        Ok(())
    }
}

fn game_address(row: &Value) -> Result<u32, String> {
    row["at"]
        .as_u64()
        .and_then(|v| u32::try_from(v).ok())
        .or_else(|| u32::from_str_radix(row["addr"].as_str()?.strip_prefix("0x")?, 16).ok())
        .ok_or_else(|| "missing game address".into())
}

fn observed_bytes(row: &Value) -> Result<Vec<u8>, String> {
    row["holds_bytes"]
        .as_str()
        .or(row["holds"].as_str())
        .and_then(sync::unhex)
        .filter(|bytes| !bytes.is_empty())
        .ok_or_else(|| "missing or invalid current game bytes".into())
}

#[cfg(all(test, unix))]
mod activation_tests;

/// What Studio says of a batch the game took on a map whose file holds no
/// metadata edits (`edit.batch`'s `unbacked`, the game's reason).
pub(super) fn unbacked_text(why: &str) -> String {
    format!("The game took the edit, but its world will not show shader or field edits on this map: {why}")
}

/// What a reload is for, in words, from the rows Pending holds under
/// After reload: "sound scenery placements", "w · colors and 2 more". An
/// empty answer is a reload asked for with nothing pending (Reload level,
/// a script applied to the test).
pub(super) fn reload_what(pending: &[Value]) -> String {
    let mut named: Vec<String> = Vec::new();
    for row in pending.iter().filter(|r| Effect::is_reload(r)) {
        let path = row["label"].as_str().or_else(|| row["path"].as_str()).unwrap_or_default();
        if path.is_empty() {
            continue;
        }
        // A scenario block's row is named by its kind ("SoundScenery").
        let name = if row["doc"] == "scenario" && path.chars().all(char::is_alphanumeric) {
            format!("{} placements", words(path))
        } else {
            path.to_owned()
        };
        if !named.contains(&name) {
            named.push(name);
        }
    }
    match named.len() {
        0 => String::new(),
        1 | 2 => named.join(" and "),
        n => format!("{}, {} and {} more", named[0], named[1], n - 2),
    }
}

/// "SoundScenery" as "sound scenery".
fn words(camel: &str) -> String {
    let mut out = String::new();
    for c in camel.chars() {
        if c.is_uppercase() && !out.is_empty() {
            out.push(' ');
        }
        out.extend(c.to_lowercase());
    }
    out
}

impl Play {
    /// Whether Studio places the own game's view (`render.view`): the
    /// editor or free camera, not the Spartan's own.
    pub(super) fn places_view(&self, app: &App) -> bool {
        self.own_game()
            && self.has_method(agent_proto_render::method::RENDER_VIEW)
            && app.pairing.view.mode() != super::camera::Mode::Player
    }
}

#[cfg(test)]
mod reload_what_tests {
    use super::*;

    #[test]
    fn a_reload_is_named_by_what_waits_for_it() {
        let block = |kind: &str| json!({"doc": "scenario", "path": kind, "effect": "reload"});
        let field = json!({"doc": "tags", "path": "w · colors (0x40)", "label": "w · colors", "effect": "reload", "class": "shape"});
        let live = json!({"doc": "tags", "path": "w · speed", "effect": "now"});
        assert_eq!(reload_what(&[]), "");
        assert_eq!(reload_what(&[live.clone()]), "", "a live row needs no reload");
        assert_eq!(reload_what(&[block("SoundScenery"), live]), "sound scenery placements");
        assert_eq!(reload_what(&[block("Weapons"), field.clone(), block("Weapons")]), "weapons placements and w · colors");
        let many = [block("Weapons"), field, block("Scenery"), block("Crates")];
        assert_eq!(reload_what(&many), "weapons placements, w · colors and 2 more");
    }
}

#[cfg(test)]
mod leaves_tests {
    use agent_proto::{Endpoint, sim::SessionKind};

    use super::*;
    use crate::app::Action;
    use crate::play::testing::{Temp, fake};

    /// The refusal of a level's edits with the game at each endpoint.
    fn refusals(tag: &str, map: &[u8]) -> Vec<Option<String>> {
        let temp = Temp::new(tag);
        let game = fake::Game::start(tag, "example", SessionKind::Local);
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        let file = temp.map("example");
        std::fs::write(&file, map).unwrap();
        app.dispatch(Action::OpenSource(file));
        let mut play = Play::new();
        // On this machine the edits go, marked or not.
        fake::pair_for_view(&mut play, &mut app, &game);
        let mut at = |endpoint: &str| {
            play.link.as_mut().unwrap().endpoint = Endpoint::parse(endpoint).unwrap();
            play.edit_refusal(&app)
        };
        vec![at("tcp://127.0.0.1:4720"), at("tcp://192.0.2.7:4720"), at("lab://host/player?act=1")]
    }

    #[test]
    fn a_marked_maps_edits_stay_off_other_machines() {
        let marked = refusals("marked-link", &crate::app::disc_mark::tests::marked_map());
        assert_eq!(marked[0], None);
        for why in &marked[1..] {
            assert!(why.as_ref().unwrap().starts_with("example is built from your own disc"), "{why:?}");
        }
        assert_eq!(refusals("unmarked-link", &scenario_edit::fixture::fixture()), [None, None, None]);
    }
}
