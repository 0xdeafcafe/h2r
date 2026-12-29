//! Reviews (docs/apps/studio/agent-api/agent-api-media.md, "Reviews"):
//! the work agents leave for the owner's verdict, listed by the History page (`ui/review.rs`) and `review.*` (`api/review.rs`).
//!
//! An item names its **target**: a bitmap slot, a screen or a tag. It is
//! `pending` until a verdict: `accepted`, `changes_asked` (with the
//! owner's comment) or `discarded`. An image item can hold a candidate, an
//! image generation job's fitted picture (`app::image_gen`), which stays
//! out of its slot until the verdict:
//!
//! - **Accept** writes the candidate into its slot and keeps it
//!   ([`App::image_accept`]: one Textures undo step and the job's
//!   provenance). A candidate of an earlier session is imported from its
//!   file ([`BitmapAction::Import`]).
//! - **Discard** drops the candidate ([`App::image_discard`]).
//! - **Regenerate** starts a job from the candidate's ([`GenInput::from`])
//!   with the prompt as edited; the item takes the new candidate and is
//!   pending again.
//!
//! A screen or a tag item's work is already in its document: the verdict
//! is the record the agent reads.
//!
//! A `plan_read` item pins a Plan bench draft at its digest
//! (`app::plan_draft`; docs/apps/studio/concepts.md, "Ownership and
//! Accept"). Its Accept approves that read, refused when the draft has
//! changed since; only the window gives its verdict (`review.resolve`
//! refuses it, `api/review.rs`).
//!
//! A `device_key` item is an export or an import of the Android debug key
//! that `device.signing` put up (`api/jobs.rs`,
//! `device_build::android_key`). Its Accept in the window copies or
//! replaces the key, on the file as it was checked; one that changed
//! since is refused, and the agent asks again.
//!
//! A `change_set` item is what an assistant made in a copy of the level
//! (`app::change_sets`, `api::tools::copy`). Its Accept in the window makes
//! those edits here, but for the ones the owner has changed since and did
//! not take.
//!
//! The list is saved on every change as `review.json`: in the edit
//! target's package (the project), else under `<data>/workspace/`
//! ([`App::review_file`]). A job's id belongs to its session and is not
//! saved; the candidate's picture path is.
//!
//! The window's buttons are [`ReviewAction`]s ([`Action::Review`]); the
//! API calls the same methods.
//!
//! [`Action::Review`]: super::Action::Review
//! [`GenInput::from`]: super::image_gen::GenInput::from

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use bitmap_edit::LayerId;
use serde_json::{Value, json};

use super::image_gen::{GenInput, RefInput};
use super::textures::BitmapAction;
use super::shell::Dest;
use super::{Action, App, Doc, Pick, UiScreens, tag_api};
use crate::device_build::android_key::{self, KeyOp, Refusal};
use crate::imagegen::{Alpha, RefOrigin};
use map::TagId;

/// The list's file name, in the project's package or the workspace.
pub const FILE: &str = "review.json";

/// Where an item stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Pending,
    Accepted,
    ChangesAsked,
    Discarded,
}

impl State {
    pub const ALL: [State; 4] = [
        State::Pending,
        State::Accepted,
        State::ChangesAsked,
        State::Discarded,
    ];

    /// Its name in the API and the file.
    pub fn name(self) -> &'static str {
        match self {
            State::Pending => "pending",
            State::Accepted => "accepted",
            State::ChangesAsked => "changes_asked",
            State::Discarded => "discarded",
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        State::ALL.into_iter().find(|x| x.name() == s)
    }

    /// Its name in the panel.
    pub fn label(self) -> &'static str {
        match self {
            State::Pending => "Pending",
            State::Accepted => "Accepted",
            State::ChangesAsked => "Changes asked",
            State::Discarded => "Discarded",
        }
    }

    /// Accepted or discarded: no later verdict changes it.
    pub fn closed(self) -> bool {
        matches!(self, State::Accepted | State::Discarded)
    }
}

/// What kind of work an item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Image,
    Screen,
    Tag,
    /// A reference card of the art bible (`app::reference`).
    Reference,
    /// An agent's read of a sketch: a Plan bench draft's marks.
    PlanRead,
    /// A concept set (`app::concepts`): only the owner's Accept publishes it.
    ConceptSet,
    /// A look proposal (`app::look`): only the owner's Accept writes it.
    LookProposal,
    /// An export or an import of the Android debug key that
    /// `device.signing` put up: only the owner's Accept moves the key.
    DeviceKey,
    /// What an assistant made in a copy of the level (`app::change_sets`):
    /// only the owner's Accept makes it in theirs.
    ChangeSet,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Image,
        Kind::Screen,
        Kind::Tag,
        Kind::Reference,
        Kind::PlanRead,
        Kind::ConceptSet,
        Kind::LookProposal,
        Kind::DeviceKey,
        Kind::ChangeSet,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Image => "image",
            Kind::Screen => "screen",
            Kind::Tag => "tag",
            Kind::Reference => "reference",
            Kind::PlanRead => "plan_read",
            Kind::ConceptSet => "concept_set",
            Kind::LookProposal => "look_proposal",
            Kind::DeviceKey => "device_key",
            Kind::ChangeSet => "change_set",
        }
    }

    /// Whether only the owner, in the window, gives this kind its verdict.
    pub fn owner_only(self) -> bool {
        match self {
            Kind::PlanRead | Kind::ConceptSet | Kind::LookProposal | Kind::DeviceKey | Kind::ChangeSet => true,
            Kind::Image | Kind::Screen | Kind::Tag | Kind::Reference => false,
        }
    }

    pub fn parse(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|x| x.name() == s)
    }

    /// The target an item of this kind takes.
    fn target_shape(self) -> &'static str {
        match self {
            Kind::Image => "{bitmap, image?}",
            Kind::Screen => "{screen, state?} or {retail, sample?}",
            Kind::Tag => "{tag}",
            Kind::Reference => "{card}",
            Kind::PlanRead => "{draft, digest?}",
            Kind::ConceptSet => "{concept_set}",
            Kind::LookProposal => "{look_proposal}",
            Kind::DeviceKey => "{device_key, path, fingerprint}",
            Kind::ChangeSet => "{change_set}",
        }
    }
}

/// What an item is about, and what selecting it opens.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// An image of a bitmap of the open map, named as `bitmap.*` names
    /// one.
    Bitmap { bitmap: String, image: usize },
    /// A screen of the UI Screens tool.
    Screen(Pick),
    /// A tag of the open map, `<group>:<path>`.
    Tag(String),
    /// A reference card of the art bible, by id.
    Card(String),
    /// A Plan bench draft of package `map`, at `digest`.
    PlanRead { map: String, draft: u64, digest: String },
    /// A concept set, by id (`concept.generate`'s `set`).
    ConceptSet(String),
    /// A look proposal, by id (`look.generate`'s `id`).
    LookProposal(String),
    /// An export or an import of the Android debug key that
    /// `device.signing` put up: the file, and the SHA-256 of the
    /// certificate as the call checked it.
    DeviceKey {
        op: KeyOp,
        path: String,
        fingerprint: String,
    },
    /// The change set of an assistant's copy, by id.
    ChangeSet(String),
}

impl Target {
    pub fn kind(&self) -> Kind {
        match self {
            Target::Bitmap { .. } => Kind::Image,
            Target::Screen(_) => Kind::Screen,
            Target::Tag(_) => Kind::Tag,
            Target::Card(_) => Kind::Reference,
            Target::PlanRead { .. } => Kind::PlanRead,
            Target::ConceptSet(_) => Kind::ConceptSet,
            Target::LookProposal(_) => Kind::LookProposal,
            Target::DeviceKey { .. } => Kind::DeviceKey,
            Target::ChangeSet(_) => Kind::ChangeSet,
        }
    }

    pub fn json(&self) -> Value {
        match self {
            Target::Bitmap { bitmap, image } => json!({"bitmap": bitmap, "image": image}),
            Target::Screen(Pick::Native { screen, state }) => {
                json!({"screen": screen, "state": state})
            }
            Target::Screen(Pick::Retail { tag, sample: None }) => json!({"retail": tag}),
            Target::Screen(Pick::Retail {
                tag,
                sample: Some(s),
            }) => json!({"retail": tag, "sample": s}),
            Target::Tag(tag) => json!({"tag": tag}),
            Target::Card(card) => json!({"card": card}),
            Target::PlanRead { map, draft, digest } => json!({"map": map, "draft": draft, "digest": digest}),
            Target::ConceptSet(set) => json!({"concept_set": set}),
            Target::LookProposal(id) => json!({"look_proposal": id}),
            Target::DeviceKey { op, path, fingerprint } => {
                json!({"device_key": op.name(), "path": path, "fingerprint": fingerprint})
            }
            Target::ChangeSet(id) => json!({"change_set": id}),
        }
    }

    /// A target from its JSON. `checked` holds one of our screens to the
    /// screens and states the tool has (a call's target); the file's
    /// targets are read as they were written.
    pub fn from_json(v: &Value, checked: bool) -> Result<Target, String> {
        let text = |k: &str| {
            v.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
        };
        // A plan read's target is pinned by Studio (`App::plan_read_target`);
        // read back from the file as it was written.
        if let Some(draft) = v.get("draft").and_then(Value::as_u64) {
            return Ok(Target::PlanRead {
                map: text("map").unwrap_or_default().to_owned(),
                draft,
                digest: text("digest").unwrap_or_default().to_owned(),
            });
        }
        if let Some(bitmap) = text("bitmap") {
            let image = match v.get("image") {
                None | Some(Value::Null) => 0,
                Some(x) => x
                    .as_u64()
                    .ok_or("target: image is a whole number")? as usize,
            };
            return Ok(Target::Bitmap {
                bitmap: bitmap.to_owned(),
                image,
            });
        }
        if let Some(screen) = text("screen") {
            let state = text("state");
            if !checked {
                return Ok(Target::Screen(Pick::Native {
                    screen: screen.to_owned(),
                    state: state.unwrap_or_default().to_owned(),
                }));
            }
            let tree = UiScreens::tree();
            let Some((_, states)) = tree.iter().find(|(n, _)| *n == screen) else {
                return Err(format!("target: no screen {screen:?} (ui.screens lists them)"));
            };
            let state = match state {
                Some(s) if states.iter().any(|x| x == s) => s.to_owned(),
                Some(s) => {
                    return Err(format!(
                        "target: {screen} has no state {s:?} ({})",
                        states.join(", ")
                    ));
                }
                None => states.first().cloned().unwrap_or_default(),
            };
            return Ok(Target::Screen(Pick::Native {
                screen: screen.to_owned(),
                state,
            }));
        }
        if let Some(tag) = text("retail") {
            return Ok(Target::Screen(Pick::Retail {
                tag: tag.to_owned(),
                sample: text("sample").map(str::to_owned),
            }));
        }
        if let Some(card) = text("card") {
            return Ok(Target::Card(card.to_owned()));
        }
        if let Some(set) = text("concept_set") {
            return Ok(Target::ConceptSet(set.to_owned()));
        }
        if let Some(id) = text("look_proposal") {
            return Ok(Target::LookProposal(id.to_owned()));
        }
        if let Some(id) = text("change_set") {
            return Ok(Target::ChangeSet(id.to_owned()));
        }
        if let Some(op) = text("device_key") {
            let op = KeyOp::parse(op)
                .ok_or_else(|| format!("target: device_key is export or import, not {op:?}"))?;
            let fingerprint = text("fingerprint")
                .filter(|f| f.len() == 64 && f.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or("target: device_key needs the 64 hexadecimal digits of fingerprint")?;
            return Ok(Target::DeviceKey {
                op,
                path: text("path")
                    .ok_or("target: device_key needs path")?
                    .to_owned(),
                fingerprint: fingerprint.to_ascii_lowercase(),
            });
        }
        if let Some(tag) = text("tag") {
            if checked && !tag.contains(':') {
                return Err(format!("target: tag is <group>:<path>, not {tag:?}"));
            }
            return Ok(Target::Tag(tag.to_owned()));
        }
        Err("target is {bitmap, image?}, {screen, state?}, {retail, sample?}, {tag}, {card} or {draft}".to_owned())
    }

    /// The target on one line, for the panel's rows.
    pub fn label(&self) -> String {
        match self {
            Target::Bitmap { bitmap, image } => format!("{bitmap} image {image}"),
            Target::Screen(Pick::Native { screen, state }) => format!("{screen} / {state}"),
            Target::Screen(Pick::Retail { tag, sample: None }) => tag.clone(),
            Target::Screen(Pick::Retail {
                tag,
                sample: Some(s),
            }) => format!("{tag} ({s})"),
            Target::Tag(tag) => tag.clone(),
            Target::Card(card) => card.clone(),
            Target::PlanRead { map, draft, digest } => {
                format!("{map} draft {draft} at {}", &digest[..digest.len().min(12)])
            }
            Target::ConceptSet(set) => format!("concept set {set}"),
            Target::LookProposal(id) => format!("look {id}"),
            Target::DeviceKey { op, path, .. } => format!("{} debug key: {path}", op.name()),
            // Its rows say what is in it.
            Target::ChangeSet(_) => "made in a copy of the level".to_owned(),
        }
    }
}

/// An image item's candidate: a generated picture waiting for the verdict.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The image generation job, while its session lasts.
    pub job: Option<u64>,
    /// The picture fitted to the slot, once the job has made it.
    pub picture: Option<PathBuf>,
    /// The prompt it was made from: what Regenerate starts with.
    pub prompt: String,
}

/// One piece of work waiting for, or holding, a verdict.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: u64,
    pub kind: Kind,
    pub title: String,
    /// What the agent says about it.
    pub note: String,
    /// None only for a picture made to a size, with no slot.
    pub target: Option<Target>,
    pub state: State,
    /// The owner's words with the verdict.
    pub comment: Option<String>,
    pub image: Option<Candidate>,
    /// Seconds since the Unix epoch.
    pub created: u64,
    /// The list's verdict count when this one was given (0 before one):
    /// what `review.wait {any}` orders the verdicts by.
    pub seq: u64,
    /// The map that was open when the item was added: where the bitmap
    /// an image item is for lives. An item read from an older list has none.
    pub map: Option<String>,
}

impl Item {
    /// The item as the API answers it and the file holds it. The file
    /// drops `image_job` ([`Reviews::file_json`]).
    pub fn json(&self) -> Value {
        let c = self.image.as_ref();
        json!({
            "id": self.id,
            "kind": self.kind.name(),
            "title": self.title,
            "note": self.note,
            "target": self.target.as_ref().map(Target::json),
            "state": self.state.name(),
            "comment": self.comment,
            "image_job": c.and_then(|c| c.job),
            "candidate": c.and_then(|c| c.picture.as_ref()).map(|p| p.display().to_string()),
            "prompt": c.map(|c| c.prompt.clone()),
            "created_unix": self.created,
            "seq": self.seq,
            "map": self.map,
        })
    }

    fn from_json(v: &Value) -> Result<Item, String> {
        let text = |k: &str| v.get(k).and_then(Value::as_str);
        let id = v["id"].as_u64().ok_or("an item has no id")?;
        let named = |k: &str| text(k).ok_or_else(|| format!("item {id} has no {k}"));
        let kind = Kind::parse(named("kind")?).ok_or_else(|| format!("item {id}: unknown kind"))?;
        let state =
            State::parse(named("state")?).ok_or_else(|| format!("item {id}: unknown state"))?;
        let target = match &v["target"] {
            Value::Null => None,
            t => Some(Target::from_json(t, false).map_err(|e| format!("item {id}: {e}"))?),
        };
        let picture = text("candidate").map(PathBuf::from);
        let image = (picture.is_some() || text("prompt").is_some()).then(|| Candidate {
            job: None,
            picture,
            prompt: text("prompt").unwrap_or_default().to_owned(),
        });
        Ok(Item {
            id,
            kind,
            title: named("title")?.to_owned(),
            note: text("note").unwrap_or_default().to_owned(),
            target,
            state,
            comment: text("comment").map(str::to_owned),
            image,
            created: v["created_unix"].as_u64().unwrap_or(0),
            seq: v["seq"].as_u64().unwrap_or(0),
            map: text("map").map(str::to_owned),
        })
    }
}

/// The review list, and what the panel shows of it.
#[derive(Clone, Debug, Default)]
pub struct Reviews {
    items: Vec<Item>,
    /// The last id given.
    next: u64,
    /// How many verdicts have been given.
    seq: u64,
    /// The file the list was read from and saves to.
    file: Option<PathBuf>,
}

impl Reviews {
    /// Oldest first.
    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// How many verdicts have been given: `review.wait {any}` waits for
    /// one past it.
    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    pub fn count(&self, state: State) -> usize {
        self.items.iter().filter(|i| i.state == state).count()
    }

    /// The items counted by state.
    pub fn counts(&self) -> Value {
        State::ALL
            .into_iter()
            .map(|s| (s.name().to_owned(), json!(self.count(s))))
            .collect::<serde_json::Map<String, Value>>()
            .into()
    }

    /// The verdict a wait is for: item `id`'s once it has one, else the
    /// earliest verdict given after `after`.
    pub fn verdict(&self, id: Option<u64>, after: u64) -> Option<&Item> {
        match id {
            Some(id) => self.get(id).filter(|i| i.state != State::Pending),
            None => self
                .items
                .iter()
                .filter(|i| i.seq > after)
                .min_by_key(|i| i.seq),
        }
    }

    fn file_json(&self) -> Value {
        let items: Vec<Value> = self
            .items
            .iter()
            .map(|i| {
                let mut v = i.json();
                v["image_job"] = Value::Null;
                v
            })
            .collect();
        json!({"next": self.next, "seq": self.seq, "items": items})
    }

    fn parse(text: &str) -> Result<Reviews, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let items = v["items"]
            .as_array()
            .ok_or("no items list")?
            .iter()
            .map(Item::from_json)
            .collect::<Result<Vec<_>, _>>()?;
        let top = |f: fn(&Item) -> u64| items.iter().map(f).max().unwrap_or(0);
        Ok(Reviews {
            next: v["next"].as_u64().unwrap_or(0).max(top(|i| i.id)),
            seq: v["seq"].as_u64().unwrap_or(0).max(top(|i| i.seq)),
            items,
            ..Reviews::default()
        })
    }

    /// The list `file` holds; none yet when there is no file. A file that
    /// does not read is an error.
    fn load(file: &Path) -> Result<Reviews, String> {
        let mut list = match std::fs::read_to_string(file) {
            Ok(text) => Reviews::parse(&text)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Reviews::default(),
            Err(e) => return Err(e.to_string()),
        };
        list.file = Some(file.to_owned());
        Ok(list)
    }

    fn save(&self) -> Result<(), String> {
        let Some(file) = &self.file else {
            return Ok(());
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let text = serde_json::to_string_pretty(&self.file_json()).map_err(|e| e.to_string())?;
        std::fs::write(file, text + "\n").map_err(|e| format!("{}: {e}", file.display()))
    }
}

/// One History command.
#[derive(Clone, Debug, PartialEq)]
pub enum ReviewAction {
    /// Show an item and open its target.
    Open(u64),
    /// Give an item its verdict (Accept, Discard, or Comment's
    /// `changes_asked`).
    Resolve {
        id: u64,
        verdict: State,
        comment: Option<String>,
    },
    /// Generate an image item's candidate again from `prompt`.
    Regenerate { id: u64, prompt: String },
    /// Take edit `row` of change set `set` over the owner's own, or not.
    Take { set: String, row: usize, take: bool },
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn no_item(id: u64) -> String {
    format!("no review {id} (review.list has them)")
}

impl App {
    /// Where the review list is saved: `review.json` in the edit target's
    /// package (the project), else under `<data>/workspace/`.
    pub fn review_file(&self) -> PathBuf {
        // The foot of the window asks each frame: the set that is kept.
        let set = self.package_set();
        let folder = |id: String| set.listed.iter().find(|l| l.id == id)?.dir.as_ref().map(PathBuf::from);
        self.edit_target()
            .and_then(folder)
            .unwrap_or_else(|| self.data_root().join("workspace"))
            .join(FILE)
    }

    /// Reads the list of the project now (another edit target, or none,
    /// is another list), and gives each finished image job's picture to
    /// its item. Every `review.*` call and the panel run this first.
    pub fn sync_reviews(&mut self) {
        let file = self.review_file();
        if self.reviews.file() != Some(file.as_path()) {
            self.reviews = match Reviews::load(&file) {
                Ok(list) => list,
                Err(e) => {
                    // Kept aside, so the next save does not write over it.
                    let aside = file.with_extension("json.unread");
                    let _ = std::fs::rename(&file, &aside);
                    self.error(format!(
                        "review: {} does not read ({e}); it is kept as {}",
                        file.display(),
                        aside.display()
                    ));
                    Reviews {
                        file: Some(file),
                        ..Reviews::default()
                    }
                }
            };
        }
        self.poll_reviews();
    }

    /// Gives each finished image job's picture to the item that holds it:
    /// what the panel runs every frame ([`Self::sync_reviews`] reads the
    /// data root, so the panel runs that less often).
    pub fn poll_reviews(&mut self) {
        self.imagegen.poll();
        let mut changed = false;
        for item in &mut self.reviews.items {
            let Some(c) = &mut item.image else { continue };
            let Some(job) = c.job.and_then(|id| self.imagegen.job(id)) else {
                continue;
            };
            if let Some(o) = job.outcome()
                && c.picture.as_ref() != Some(&o.fitted)
            {
                c.picture = Some(o.fitted.clone());
                changed = true;
            }
        }
        if changed {
            self.save_reviews();
        }
    }

    fn save_reviews(&mut self) {
        if let Err(e) = self.reviews.save() {
            self.error(format!("review: the list is not saved: {e}"));
        }
    }

    /// An item as `review.*` answers it: [`Item::json`] and `image_state`,
    /// its job's state (`running`, `done`, `failed` with `image_why`), or
    /// `kept` for a candidate of an earlier session.
    pub fn review_json(&self, item: &Item) -> Value {
        let mut v = item.json();
        if let Some(c) = &item.image {
            match c.job.and_then(|id| self.imagegen.job(id)) {
                Some(job) => {
                    v["image_state"] = json!(job.state_name());
                    if let Some(e) = job.error() {
                        v["image_why"] = json!(e.message());
                    }
                }
                None => {
                    v["image_job"] = Value::Null;
                    v["image_state"] = json!(if c.picture.is_some() { "kept" } else { "gone" });
                }
            }
        }
        v
    }

    /// Adds an item for the owner's verdict; its id. `image_job` makes
    /// that job's picture the candidate, and its slot the target when
    /// none is given.
    pub fn review_add(
        &mut self,
        kind: Kind,
        title: &str,
        note: &str,
        target: Option<Target>,
        image_job: Option<u64>,
    ) -> Result<u64, String> {
        self.sync_reviews();
        if title.trim().is_empty() {
            return Err("title is empty".to_owned());
        }
        let mut target = target;
        let mut image = None;
        if let Some(id) = image_job {
            if kind != Kind::Image {
                return Err(format!("image_job goes with kind image, not {}", kind.name()));
            }
            let job = self
                .imagegen
                .job(id)
                .ok_or_else(|| format!("no image {id} (image.result lists the last ones)"))?;
            let slot = job.spec.slot.clone();
            image = Some(Candidate {
                job: Some(id),
                picture: job.outcome().map(|o| o.fitted.clone()),
                prompt: job.spec.prompt.clone(),
            });
            if let Some(slot) = slot {
                if let Some(Target::Bitmap { bitmap, image }) = &target
                    && (*image != slot.image
                        || self.resolve_bitmap(bitmap).is_ok_and(|tag| tag != slot.tag))
                {
                    return Err(format!(
                        "target {bitmap} image {image} is not image {id}'s slot, {} image {}",
                        slot.bitmap, slot.image
                    ));
                }
                target = Some(Target::Bitmap {
                    bitmap: slot.bitmap,
                    image: slot.image,
                });
            }
        }
        if let Some(Target::Card(id)) = &target {
            let entry = self
                .reference
                .entry(id)
                .ok_or_else(|| format!("target: no card {id:?} (reference.list has them)"))?;
            if entry.state != reference_kit::card::State::Proposed {
                return Err(format!(
                    "target: card {id} is {}: only a proposed card goes to review",
                    entry.state.id()
                ));
            }
        }
        if let Some(Target::ConceptSet(set)) = &target
            && self.concepts.set(set).is_none()
        {
            return Err(format!("target: no concept set {set:?} in this session (concept.generate answers one)"));
        }
        if let Some(Target::LookProposal(id)) = &target
            && self.look.proposal(id).is_none()
        {
            return Err(format!("target: no look proposal {id:?} in this session (look.generate answers one)"));
        }
        if let Some(Target::ChangeSet(id)) = &target {
            self.change_set(id)?;
        }
        match &target {
            Some(t) if t.kind() != kind => {
                return Err(format!(
                    "a {} item's target is {}",
                    kind.name(),
                    kind.target_shape()
                ));
            }
            None if image.is_none() => {
                return Err(format!(
                    "target is required: {} (only an image job made to a size has none)",
                    kind.target_shape()
                ));
            }
            _ => {}
        }
        let id = self.reviews.next + 1;
        self.reviews.next = id;
        self.reviews.items.push(Item {
            id,
            kind,
            title: title.trim().to_owned(),
            note: note.trim().to_owned(),
            target,
            state: State::Pending,
            comment: None,
            image,
            created: now(),
            seq: 0,
            map: self.loaded_map().map(str::to_owned),
        });
        self.save_reviews();
        self.info(format!("review {id}: {} waits for a verdict", title.trim()));
        Ok(id)
    }

    /// Puts item `id` up again with its work made anew: pending, under
    /// `title` and `note`. Its id.
    pub(crate) fn review_again(&mut self, id: u64, title: &str, note: &str) -> Result<u64, String> {
        let item = self.reviews.get_mut(id).ok_or_else(|| no_item(id))?;
        item.title = title.trim().to_owned();
        item.note = note.trim().to_owned();
        item.state = State::Pending;
        self.save_reviews();
        self.info(format!("review {id}: {} waits for a verdict again", title.trim()));
        Ok(id)
    }

    /// `image.generate`'s `review`: queues job `job`'s picture for the
    /// owner. A job regenerated `from` the candidate of an open item
    /// becomes that item's candidate, pending again; any other job is a
    /// new item. The item's id.
    pub fn review_queue_image(
        &mut self,
        job: u64,
        title: &str,
        note: &str,
        from: Option<u64>,
    ) -> Result<u64, String> {
        self.sync_reviews();
        let held = from.and_then(|f| {
            self.reviews
                .items
                .iter()
                .find(|i| {
                    !i.state.closed() && i.image.as_ref().is_some_and(|c| c.job == Some(f))
                })
                .map(|i| i.id)
        });
        let Some(id) = held else {
            return self.review_add(Kind::Image, title, note, None, Some(job));
        };
        if title.trim().is_empty() {
            return Err("title is empty".to_owned());
        }
        let prompt = self
            .imagegen
            .job(job)
            .map(|j| j.spec.prompt.clone())
            .ok_or_else(|| format!("no image {job} (image.result lists the last ones)"))?;
        let item = self.reviews.get_mut(id).expect("found above");
        item.title = title.trim().to_owned();
        item.note = note.trim().to_owned();
        item.state = State::Pending;
        item.image = Some(Candidate {
            job: Some(job),
            picture: None,
            prompt,
        });
        self.save_reviews();
        self.info(format!("review {id}: a new candidate (image {job}) waits for a verdict"));
        Ok(id)
    }

    /// Gives item `id` its verdict: `accepted`, `changes_asked` (which
    /// needs the comment) or `discarded`. Accepting an image writes its
    /// candidate into the slot and keeps it; discarding drops the
    /// candidate. What was done, as one line.
    pub fn review_resolve(
        &mut self,
        id: u64,
        verdict: State,
        comment: Option<&str>,
    ) -> Result<String, String> {
        self.review_resolve_by(id, verdict, comment, true)
    }

    /// [`Self::review_resolve`] for a verdict that is not the owner's (an
    /// agent's call): it cannot approve a card, since only the owner's
    /// verdict moves a card to `approved`.
    pub fn review_resolve_by(
        &mut self,
        id: u64,
        verdict: State,
        comment: Option<&str>,
        owner: bool,
    ) -> Result<String, String> {
        self.sync_reviews();
        let item = self.reviews.get(id).cloned().ok_or_else(|| no_item(id))?;
        let comment = comment.map(str::trim).filter(|c| !c.is_empty());
        match verdict {
            State::Pending => {
                return Err("a verdict is accepted, changes_asked or discarded".to_owned());
            }
            State::ChangesAsked if comment.is_none() => {
                return Err("changes_asked needs a comment: say what to change".to_owned());
            }
            _ => {}
        }
        if item.state.closed() {
            return Err(format!("review {id} is already {}", item.state.name()));
        }
        // A card's state moves with the verdict, before the item does, so a
        // refusal leaves both as they were.
        let mut moved = None;
        if let Some(Target::Card(card)) = &item.target {
            if verdict == State::Accepted && !owner {
                return Err(
                    "only the owner's verdict approves a card: accept it in History".to_owned()
                );
            }
            if let Some(to) = self.reference_verdict_plan(card, verdict)? {
                self.reference_set_state(card, to)?;
                moved = Some(format!("card {card} is {}", to.id()));
            }
        }
        // A concept set is published by the owner's Accept alone; the
        // other verdicts publish nothing.
        if let Some(Target::ConceptSet(set)) = &item.target
            && verdict == State::Accepted
        {
            if !owner {
                return Err("only the owner accepts a concept set: Accept it in History".to_owned());
            }
            let receipt = self.concept_accept(set)?;
            moved = Some(format!(
                "concept set {set} is in the package ({} files)",
                receipt["written"].as_array().map_or(0, Vec::len)
            ));
        }
        // A look is written by the owner's Accept alone; Discard drops the
        // proposal and writes nothing.
        if let Some(Target::LookProposal(look)) = &item.target {
            match verdict {
                State::Accepted if !owner => {
                    return Err("only the owner accepts a look: Accept it in History".to_owned());
                }
                State::Accepted => {
                    let receipt = self.look_accept(look)?;
                    moved = Some(format!(
                        "look {look} is in the package ({} files)",
                        receipt["written"].as_array().map_or(0, Vec::len)
                    ));
                }
                State::Discarded => {
                    if self.look.proposal(look).is_some_and(|p| p.receipt.is_none()) {
                        self.look_discard(look)?;
                    }
                    moved = Some(format!("look {look} is dropped; nothing was written"));
                }
                _ => {}
            }
        }
        // A change set is made in the level by the owner's Accept alone.
        if let Some(Target::ChangeSet(set)) = &item.target {
            match verdict {
                State::Accepted if !owner => {
                    return Err("only the owner accepts a change set: Accept it in History".to_owned());
                }
                State::Accepted => moved = Some(self.change_set_accept(set)?),
                State::Discarded => moved = Some("your level stays as it is".to_owned()),
                _ => {}
            }
        }
        // The Android debug key moves by the owner's Accept alone, on the
        // file as it was checked; Discard moves nothing.
        if let Some(Target::DeviceKey {
            op,
            path,
            fingerprint,
        }) = &item.target
        {
            match verdict {
                State::Accepted => {
                    if !owner {
                        return Err(
                            "only the owner moves the debug key: Accept it in History"
                                .to_owned(),
                        );
                    }
                    moved = Some(Self::device_key_accept(*op, path, fingerprint)?);
                }
                State::Discarded => {
                    moved = Some("nothing moves: the debug key stays as it is".to_owned())
                }
                _ => {}
            }
        }
        let live = |app: &App, c: &Candidate| c.job.filter(|j| app.imagegen.job(*j).is_some());
        let read = match (&item.target, verdict) {
            (Some(Target::PlanRead { draft, digest, .. }), State::Accepted) => {
                Some(self.plan_approve(*draft, digest, id)?)
            }
            _ => None,
        };
        let done = if let Some(line) = read {
            line
        } else {
            match (verdict, &item.image) {
                (State::Accepted, Some(c)) => match live(&*self, c) {
                    Some(job) => {
                        self.image_accept(job, None)?;
                        format!("image {job} is in its slot and saves with the map")
                    }
                    None => self.review_import(id, &item, c)?,
                },
                (State::Discarded, Some(c)) => match live(&*self, c) {
                    Some(job) => self.image_discard(job)?,
                    None => "the candidate is dropped".to_owned(),
                },
                (State::Accepted | State::Discarded, None) if moved.is_some() => {
                    moved.take().unwrap_or_default()
                }
                (State::ChangesAsked, None) if moved.is_some() => {
                    format!("{}; the agent reads the comment", moved.take().unwrap_or_default())
                }
                (State::Accepted, None) => "the work stays as it is".to_owned(),
                (State::Discarded, None) => {
                    "the work is not wanted: the agent takes its edits out".to_owned()
                }
                _ => "the agent reads the comment".to_owned(),
            }
        };
        self.reviews.seq += 1;
        let seq = self.reviews.seq;
        let item = self.reviews.get_mut(id).expect("read above");
        item.state = verdict;
        item.seq = seq;
        if let Some(c) = comment {
            item.comment = Some(c.to_owned());
        }
        self.save_reviews();
        let line = format!("review {id}: {}; {done}", verdict.name());
        self.info(line.clone());
        Ok(line)
    }

    /// The owner's Accept of a `device_key` item: the export or the import
    /// `device.signing` put up, on the file as it was checked then. What
    /// was done, as one line.
    fn device_key_accept(op: KeyOp, path: &str, fingerprint: &str) -> Result<String, String> {
        let words = |why: Refusal| why.words();
        let key = android_key::path();
        let file = Path::new(path);
        let changed =
            || format!("{path} changed since it was put to review: ask again with device.signing");
        let here = host_shell::words::this_computer();
        match op {
            KeyOp::Export => {
                let certificate = android_key::check_export(&key, file).map_err(words)?;
                if certificate.fingerprint != fingerprint {
                    return Err(format!("{here}'s debug key changed since it was put to review: ask again"));
                }
                android_key::export(&key, file).map_err(words)?;
                Ok(format!(
                    "{here}'s debug key {} is copied to {}",
                    certificate.groups(),
                    file.display()
                ))
            }
            KeyOp::Import => {
                let certificate = android_key::read(file).map_err(words)?;
                if certificate.fingerprint != fingerprint {
                    return Err(changed());
                }
                let imported = android_key::import(file, &key).map_err(words)?;
                let kept = match &imported.backup {
                    Some(backup) => format!(
                        "; the previous one is kept beside it as {}",
                        backup.file_name().map_or_else(
                            || backup.display().to_string(),
                            |n| n.to_string_lossy().into_owned()
                        )
                    ),
                    None => String::new(),
                };
                Ok(format!(
                    "the debug key {} is {here}'s{kept}",
                    imported.certificate.groups()
                ))
            }
        }
    }

    /// The bitmap of an image item, with the image the item is for in it.
    /// A Studio that has just started has no map open, and a picture for a
    /// bitmap slot is opened, regenerated and accepted in the map its
    /// bitmap lives in: with no map open, that map is opened here (the one
    /// the item was queued in; an older item's, the main menu's, where the
    /// interface art lives). A map that is open stays: the message then
    /// names the one the picture belongs to. An image an earlier session
    /// added for the picture is not in the map until the picture is
    /// accepted, so a kept candidate's slot is added back, empty.
    fn review_bitmap(&mut self, item: &Item) -> Result<TagId, String> {
        let Some(Target::Bitmap { bitmap, image }) = &item.target else {
            return Err(format!("review {} is not a picture for a bitmap slot", item.id));
        };
        let (bitmap, image) = (bitmap.clone(), *image);
        if !self.session.is_open() {
            let map = item.map.clone().unwrap_or_else(|| super::cinematics::MENU_MAP.to_owned());
            self.dispatch(Action::SelectMap(map.clone()));
            if self.loaded_map() != Some(map.as_str()) {
                return Err(format!(
                    "no map is open, and {map} did not open: it holds the bitmap this picture is for"
                ));
            }
        }
        let tag = self.resolve_bitmap(&bitmap).map_err(|e| match &item.map {
            Some(map) if self.loaded_map() != Some(map.as_str()) => {
                format!("{e}: the picture belongs to the {map} map, which is not the one open")
            }
            _ => e,
        })?;
        // The bitmap is read into the Textures tool first: its image count
        // is known there, and nowhere else, once the map has changed.
        self.ensure_bitmap(tag)?;
        while self.textures.open.get(&tag).is_some_and(|t| t.images.len() <= image as usize) {
            self.image_new_slot(&bitmap, 0, None)?;
        }
        Ok(tag)
    }

    /// Has item `id`, which was discarded, wait for the owner's verdict
    /// again. A discard only takes out what was made, which is all still
    /// here: a set is a file, a picture goes into its slot with the verdict.
    pub(crate) fn review_undiscard(&mut self, id: u64) -> Result<(), String> {
        self.sync_reviews();
        let item = self.reviews.get(id).cloned().ok_or_else(|| no_item(id))?;
        if item.state != State::Discarded {
            return Err(format!("review {id} is {}, not discarded", item.state.name()));
        }
        match &item.target {
            Some(Target::Card(card)) => self.reference_set_state(card, reference_kit::card::State::Proposed)?,
            Some(Target::LookProposal(look)) => self.look_again(look)?,
            Some(Target::ChangeSet(set)) => drop(self.change_set(set)?),
            _ => {}
        }
        self.reviews.seq += 1;
        let again = self.reviews.get_mut(id).expect("read above");
        (again.state, again.comment, again.seq) = (State::Pending, None, 0);
        self.save_reviews();
        self.info(format!("{} waits for you again", item.title));
        Ok(())
    }

    /// Accepts a candidate whose job is gone (an earlier session's): its
    /// picture imported into the slot as one Textures undo step.
    fn review_import(&mut self, id: u64, item: &Item, c: &Candidate) -> Result<String, String> {
        let (Some(path), Some(Target::Bitmap { bitmap, image })) = (&c.picture, &item.target)
        else {
            return Err(format!(
                "review {id} has no picture and slot to accept: regenerate it, or discard it"
            ));
        };
        if !path.is_file() {
            return Err(format!(
                "review {id}'s candidate {} is gone: regenerate it, or discard it",
                path.display()
            ));
        }
        let tag = self.review_bitmap(item)?;
        self.bitmap_action(BitmapAction::Select { tag, image: *image })?;
        self.bitmap_action(BitmapAction::Import {
            tag,
            layer: LayerId::new(*image as u32, 0, 0),
            rect: None,
            path: path.clone(),
        })?;
        Ok(format!("{} is in {bitmap} image {image} and saves with the map", path.display()))
    }

    /// Generates an image item's candidate again from `prompt`: a job
    /// `from` the candidate's, with its references and alpha, for the
    /// same slot. The item takes the new job and is pending again. The
    /// job's id.
    pub fn review_regenerate(&mut self, id: u64, prompt: &str) -> Result<u64, String> {
        self.sync_reviews();
        let item = self.reviews.get(id).cloned().ok_or_else(|| no_item(id))?;
        if item.state.closed() {
            return Err(format!("review {id} is already {}", item.state.name()));
        }
        let Some(Target::Bitmap { bitmap, image }) = &item.target else {
            return Err(format!(
                "review {id} is not a picture for a bitmap slot: only those regenerate"
            ));
        };
        if prompt.trim().is_empty() {
            return Err("the prompt is empty".to_owned());
        }
        self.review_bitmap(&item)?;
        let previous = item
            .image
            .as_ref()
            .and_then(|c| c.job)
            .and_then(|j| self.imagegen.job(j));
        let from = previous.map(|j| j.id);
        let (references, alpha) = match previous {
            Some(job) => (
                job.spec
                    .references
                    .iter()
                    .map(|r| match &r.origin {
                        RefOrigin::File | RefOrigin::Picked => RefInput::File(r.path.clone()),
                        RefOrigin::Map { bitmap, image } => RefInput::Map {
                            bitmap: bitmap.clone(),
                            image: *image,
                        },
                    })
                    .collect(),
                job.spec.alpha,
            ),
            None => (Vec::new(), Alpha::Auto),
        };
        let job = self.image_generate(GenInput {
            prompt: prompt.trim().to_owned(),
            references,
            slot: Some((bitmap.clone(), *image)),
            size: None,
            alpha,
            out: None,
            from,
        })?;
        let item = self.reviews.get_mut(id).expect("read above");
        item.state = State::Pending;
        item.image = Some(Candidate {
            job: Some(job),
            picture: None,
            prompt: prompt.trim().to_owned(),
        });
        self.save_reviews();
        self.info(format!("review {id}: regenerating as image {job}"));
        Ok(job)
    }

    /// Open History on the work that needs a verdict.
    pub(crate) fn open_review_history(&mut self) {
        self.open_tool_page(super::shell::LinkPage::History);
        self.past.page.saves_open = false;
        self.past.page.package_id = None;
        self.past.page.filter = super::past::Filter { reviews_only: true, ..Default::default() };
        self.past.pick(None);
    }

    /// Open its target tab, then show the item in History.
    pub fn review_open(&mut self, id: u64) -> Result<(), String> {
        self.sync_reviews();
        if self.reviews.get(id).is_none() {
            return Err(no_item(id));
        }
        let target = self.review_target(id);
        self.open_tool_page(super::shell::LinkPage::History);
        self.past.look(None);
        self.past.page.choosing = false;
        self.past.page.saves_open = false;
        self.past.page.package_id = None;
        self.past.page.filter = Default::default();
        self.past.pick(Some(format!("review:{id}")));
        target
    }

    /// Opens its target: the bitmap's
    /// image in the Textures tool, the screen in the UI Screens tool
    /// (drawn as `ui.render` draws it), the tag in its editor, a plan's
    /// read in World. Every route goes through the one resolver
    /// ([`App::go`]), so a review opens the tab a Problems row or a pick
    /// of the same asset opens.
    pub(super) fn review_target(&mut self, id: u64) -> Result<(), String> {
        let item = self.reviews.get(id).cloned().ok_or_else(|| no_item(id))?;
        match &item.target {
            Some(Target::Bitmap { bitmap, image }) => {
                let tag = self.review_bitmap(&item)?;
                self.go(Dest::Doc(Doc::Tag(tag)))?;
                self.bitmap_action(BitmapAction::Select { tag, image: *image })?;
            }
            Some(Target::Screen(pick)) => {
                self.go(Dest::Key("ui".into()))?;
                self.dispatch(Action::UiPick(pick.clone()));
            }
            Some(Target::Card(card)) => self.reference_open(card),
            // The panel itself shows the set: clay beside each painting.
            Some(Target::ConceptSet(_)) => {}
            // The panel shows the look: painting, previews and outlines.
            Some(Target::LookProposal(_)) => {}
            // The panel says what Accept does with the file.
            Some(Target::DeviceKey { .. }) => {}
            // The panel lists its edits beside what the level says.
            Some(Target::ChangeSet(_)) => {}
            Some(Target::Tag(text)) => {
                self.sync_tags();
                if tag_api::find_tag(&self.tags, text).is_none() {
                    return Err(format!("no tag {text} in the open scenario"));
                }
                self.go(Dest::Key(format!("tag:{text}")))?;
            }
            Some(Target::PlanRead { map, .. }) => {
                // The sketch and the marks are in the World's Plan layer:
                // block-out edits the level, so World comes forward.
                self.blockout_set_mode(true, Some(map.as_str())).map_err(|e| e.message)?;
                self.plan_follow(Some(map.as_str())).map_err(|e| e.message)?;
                self.plan.show = true;
                self.go(Dest::Level)?;
            }
            None => {}
        }
        Ok(())
    }

    /// Runs one [`ReviewAction`], logging why it failed.
    pub(super) fn run_review(&mut self, action: ReviewAction) {
        let r = match action {
            ReviewAction::Open(id) => self.review_open(id),
            ReviewAction::Resolve {
                id,
                verdict,
                comment,
            } => self
                .review_resolve(id, verdict, comment.as_deref())
                .map(drop),
            ReviewAction::Regenerate { id, prompt } => {
                self.review_regenerate(id, &prompt).map(drop)
            }
            ReviewAction::Take { set, row, take } => self.change_set_take(&set, row, take),
        };
        if let Err(e) = r {
            self.error(format!("review: {e}"));
        }
    }
}
