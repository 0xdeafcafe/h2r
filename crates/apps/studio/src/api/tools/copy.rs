//! `copy.*`: an assistant's copy of the owner's level, and the change set
//! that comes back from it (docs/apps/studio/agent-api/studio-tools.md, "A
//! copy of its own"). The owner's Studio writes the copy ([`start`]); a
//! Studio with no window opens it ([`open`]) and is where the assistant
//! works; what `change` did there is a set ([`set`]) that `history` with do
//! offer puts before the owner ([`offer`]). `h2studio mcp` carries it from
//! one Studio to the other.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use editor_core::MapSource;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{Api, P, Reply, err, review};
use super::{Answer, Desk, RpcError, bring};
use crate::app::assistants::WorksIn;
use crate::app::change_sets::{ChangeSet, Fit, Stands, summary};
use crate::app::patch_store::SCRATCH;
use crate::app::review::{Kind, State, Target};
use crate::app::string_drafts::{DraftFilter, DraftKey};
use crate::app::{App, agent_edit, package_doc};

/// What a copy's folder says of it.
const ABOUT: &str = "copy.json";
/// A copy nobody ended is deleted by the next one after this long.
const OLD: Duration = Duration::from_secs(2 * 24 * 60 * 60);
/// Rows of a set one answer lists.
const LISTED: usize = 60;

/// This Studio holds a copy: which, and of what.
#[derive(Debug)]
pub(in crate::api) struct Copy {
    id: String,
    level: String,
    package: String,
}

fn failed(what: &Path, e: impl std::fmt::Display) -> RpcError {
    err(code::FAILED, format!("{}: {e}", what.display()))
}

/// Why `change` does not run here: the owner has assistants work in a copy,
/// and this is their own level.
pub(super) fn may_change(desk: &Desk) -> Result<(), RpcError> {
    let level = desk.app.loaded_map().map(str::to_owned);
    if let Some(copy) = &desk.api.copy {
        return match level {
            Some(level) if level != copy.level => Err(err(
                code::REFUSED,
                format!("this copy is of {}, and {level} is open: a set is of one level. call doc.open with {}, or tell the owner", copy.level, copy.level),
            )),
            _ => Ok(()),
        };
    }
    match live(&*desk.api, &*desk.app) {
        Some(_) => Ok(()),
        None => Err(in_a_copy()),
    }
}

/// Whether `call` may run `method` here: in the owner's own level only what
/// reads, or is of the window and its reviews, when assistants work in a
/// copy.
pub(super) fn may_call(desk: &Desk, method: &str) -> Result<(), RpcError> {
    let free = desk.api.copy.is_some() || live(&*desk.api, &*desk.app).is_some();
    match free || agent_edit::inspection(method) || studio_proto::tools::is_owners(method) {
        true => Ok(()),
        false => Err(in_a_copy()),
    }
}

/// The refusal `h2studio mcp` answers by making the copy.
fn in_a_copy() -> RpcError {
    let mut e = err(code::REFUSED, "the owner has assistants work in a copy (Tools > Settings), and this is their own level. h2studio mcp makes the copy by itself");
    e.data = Some(json!({"why": studio_proto::tools::IN_A_COPY}));
    e
}

/// Whether an assistant that is to edit gets a copy from this Studio.
pub(super) fn copies_here(desk: &Desk) -> bool {
    desk.api.copy.is_none() && live(&*desk.api, &*desk.app).is_none()
}

/// Why an assistant works in the owner's own level; `None` when it is to
/// work in a copy.
fn live(api: &Api, app: &App) -> Option<&'static str> {
    if app.assistants.works_in() == WorksIn::Live {
        return Some("the owner has it so");
    }
    if !api.window {
        return Some("this Studio has no window, so nobody works in it");
    }
    if app.agent_edits.open().is_some() {
        return Some("the owner asked for one edit where they see it (Ask Agent)");
    }
    app.loaded_map().is_none().then_some("no level is open")
}

pub(in crate::api) fn call(api: &mut Api, app: &mut App, method: &str, p: &P) -> Reply {
    match method {
        m::COPY_SETTING => setting(app, p),
        m::COPY_START => start(api, app),
        m::COPY_OPEN => open(api, app, p),
        m::COPY_SET => set(api, app),
        m::COPY_READ => read(app, p),
        m::COPY_TAKE => take(app, p),
        _ => Err(err(code::METHOD_NOT_FOUND, format!("no method {method}"))),
    }
}

fn setting(app: &mut App, p: &P) -> Reply {
    if let Some(word) = p.opt_str("works_in")? {
        let to = WorksIn::parse(word).ok_or_else(|| err(code::INVALID_PARAMS, format!("works_in: live or copy (not {word:?})")))?;
        app.assistants.set_works_in(to).map_err(|e| err(code::FAILED, format!("the setting was not kept: {e}")))?;
    }
    Ok(json!({"works_in": app.assistants.works_in().word()}))
}

fn copies() -> PathBuf {
    match cfg!(test) {
        true => std::env::temp_dir().join(format!("h2s-copies-{}", std::process::id())),
        false => studio_proto::output_dir().join("copies"),
    }
}

/// Deletes the copies that were left behind.
fn prune(all: &Path) {
    let now = SystemTime::now();
    for entry in std::fs::read_dir(all).into_iter().flatten().flatten() {
        let made = entry.metadata().and_then(|about| about.modified());
        if made.is_ok_and(|made| now.duration_since(made).is_ok_and(|age| age > OLD)) {
            // One that does not go now goes with the next copy.
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Where the retail data the open level shares comes from.
fn shared_from(app: &App) -> Option<PathBuf> {
    match app.source() {
        Some(MapSource::Disc(disc)) => Some(disc.path().to_owned()),
        Some(MapSource::Folder(maps)) => Some(maps.clone()),
        _ => app.halo2_fallback().map(Path::to_owned),
    }
}

/// Writes the open level as it is now, unsaved edits and all, the package
/// saves go to and the drafted texts into a folder of its own.
fn start(api: &Api, app: &mut App) -> Reply {
    if let Some(why) = live(api, app) {
        return Ok(json!({"works_in": "live", "why": why}));
    }
    let level = app.loaded_map().unwrap_or_default().to_owned();
    prune(&copies());
    static MADE: AtomicU32 = AtomicU32::new(0);
    let made = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis();
    let id = format!("{made:x}-{:x}-{:x}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
    let dir = copies().join(&id);
    let data = dir.join("data");
    std::fs::create_dir_all(&data).map_err(|e| failed(&data, e))?;
    let wrote = write(app, &dir, &data, &id, &level);
    if wrote.is_err() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    wrote
}

fn write(app: &mut App, dir: &Path, data: &Path, id: &str, level: &str) -> Reply {
    let map = dir.join(format!("{level}.map"));
    app.write_level_copy(&map).map_err(|why| failed(&map, why))?;
    let package = app.patch_package(None);
    if let Ok(from) = package_doc::package_dir(&app.data_root(), &package) {
        let of = from.strip_prefix(app.data_root()).map(Path::to_owned).unwrap_or_else(|_| Path::new("packages").join(&package));
        crate::app::light_recipe::copy_dir(&from, &data.join(of)).map_err(|e| failed(&from, e))?;
    }
    let filter = DraftFilter { map: Some(level.to_owned()), package: Some(package.clone()), ..Default::default() };
    let texts: Vec<Value> = app.string_drafts.matching(&filter).into_iter().map(|(key, text)| json!({"id": key.id, "language": key.language, "text": text})).collect();
    let camera = app.session.camera();
    let about = json!({
        "id": id,
        "level": level,
        "map": format!("{level}.map"),
        "package": package,
        "strings": texts,
        "camera": {"target": camera.target, "yaw": camera.yaw, "pitch": camera.pitch, "distance": camera.distance},
    });
    let file = dir.join(ABOUT);
    std::fs::write(&file, about.to_string()).map_err(|e| failed(&file, e))?;
    let shared = shared_from(app);
    app.info(format!("an assistant works in a copy of {level}"));
    Ok(json!({"works_in": "copy", "id": id, "dir": dir, "data": data, "shared": shared, "level": level}))
}

/// Opens the copy in `dir`, in a Studio that has nothing of anybody's open.
fn open(api: &mut Api, app: &mut App, p: &P) -> Reply {
    if api.window || app.loaded_map().is_some_and(|_| app.is_dirty()) {
        return Err(err(code::REFUSED, "a copy opens in a Studio with no window and no unsaved edits: h2studio mcp starts one"));
    }
    let dir = PathBuf::from(p.str("dir")?);
    let file = dir.join(ABOUT);
    let text = std::fs::read(&file).map_err(|e| failed(&file, e))?;
    let about: Value = serde_json::from_slice(&text).map_err(|e| failed(&file, e))?;
    let word = |key: &str| about[key].as_str().unwrap_or_default().to_owned();
    let (id, level, package) = (word("id"), word("level"), word("package"));
    // Unsorted is where saves go with none chosen.
    if package != SCRATCH {
        api.call(app, m::PACKAGE_TARGET, json!({"id": package}))?;
    }
    // The map holds what the packages give it.
    app.edits_stay_here();
    api.call(app, m::DOC_OPEN, json!({"path": dir.join(word("map"))}))?;
    if app.loaded_map() != Some(level.as_str()) {
        return Err(err(code::FAILED, format!("the copy opened as {:?} and not as {level}", app.loaded_map())));
    }
    let texts = about["strings"].as_array().into_iter().flatten().map(|row| {
        let word = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
        (DraftKey { map: level.clone(), language: word("language"), id: word("id"), package: package.clone() }, word("text"))
    });
    let texts: Vec<_> = texts.collect();
    if !texts.is_empty() {
        app.string_drafts.set_many(texts, "The owner's own".into());
    }
    let number = |value: &Value| value.as_f64().unwrap_or_default() as f32;
    let (from, camera) = (&about["camera"], app.session.camera_mut());
    if from["distance"].is_number() {
        camera.target = [number(&from["target"][0]), number(&from["target"][1]), number(&from["target"][2])];
        (camera.yaw, camera.pitch, camera.distance) = (number(&from["yaw"]), number(&from["pitch"]), number(&from["distance"]));
    }
    api.made = Default::default();
    api.copy = Some(Copy { id: id.clone(), level: level.clone(), package });
    Ok(json!({"id": id, "level": level}))
}

/// What `change` did in this copy.
fn set(api: &mut Api, app: &mut App) -> Reply {
    let Some(copy) = &api.copy else {
        return Err(err(code::REFUSED, "this Studio holds no copy"));
    };
    let (id, level, package) = (copy.id.clone(), copy.level.clone(), copy.package.clone());
    let entries = bring::folded(api.made.entries(app));
    let left_out = app.steps_beside(&api.made.steps());
    let edits = entries.len();
    let set = ChangeSet { id, title: String::new(), level, package, entries, left_out };
    let set = serde_json::to_value(&set).map_err(|e| err(code::FAILED, e.to_string()))?;
    Ok(json!({"edits": edits, "left_out": left_out, "set": set}))
}

/// One edit of a set beside the owner's level, as an answer has it.
fn row(at: usize, fit: &Fit) -> Value {
    let mut row = json!({"row": at, "id": fit.id, "path": fit.path, "was": fit.was, "now": fit.now, "stands": fit.stands.word()});
    if let Some(verb) = &fit.verb {
        row["do"] = json!(verb);
    }
    if let Some(yours) = &fit.yours {
        row["owners"] = yours.clone();
    }
    if let Stands::Moved(why) | Stands::Refused(why) = &fit.stands {
        row["why"] = json!(why);
    }
    if fit.take {
        row["take"] = json!(true);
    }
    row
}

/// Puts the set of a copy before the owner, over the one the same copy
/// offered before.
pub(super) fn offer(desk: &mut Desk, p: &P) -> Result<Answer, RpcError> {
    let Some(given) = desk.set.take() else {
        if desk.api.copy.is_some() {
            return Err(err(code::REFUSED, "this is the copy itself: h2studio mcp takes its set to the owner's Studio"));
        }
        return Ok(Answer::new("There is nothing to offer: you work in the owner's own level, and what you changed is there already.", Value::Null));
    };
    let mut set: ChangeSet = serde_json::from_value(given).map_err(|e| err(code::INVALID_PARAMS, format!("set: {e}")))?;
    if set.entries.is_empty() {
        return Err(err(code::REFUSED, "the copy has no edits that change makes: there is nothing to offer"));
    }
    set.title = p.opt_str("label")?.map(str::trim).filter(|title| !title.is_empty()).unwrap_or("An assistant's changes").chars().take(80).collect();
    let note = p.opt_str("note")?.unwrap_or_default().to_owned();
    let app = &mut *desk.app;
    app.sync_reviews();
    let earlier = app.reviews.items().iter().rev().find(|item| item.target == Some(Target::ChangeSet(set.id.clone())));
    let earlier = earlier.map(|item| (item.id, item.state));
    if let Some((_, state)) = earlier.filter(|(_, state)| state.closed()) {
        return Err(err(code::REFUSED, format!("the owner has decided on this copy's set: it is {}. Your next change starts a new copy", state.name())));
    }
    let failed = |why: String| err(code::FAILED, why);
    // What the owner took of the set before is asked again: it may be of
    // another edit now.
    for entry in &mut set.entries {
        entry.take = false;
    }
    app.keep_change_set(&set).map_err(failed)?;
    let review = match earlier {
        Some((id, _)) => app.review_again(id, &set.title, &note).map_err(review::refused)?,
        None => app.review_add(Kind::ChangeSet, &set.title, &note, Some(Target::ChangeSet(set.id.clone())), None).map_err(review::refused)?,
    };
    let mut data = json!({"review": review, "set": set.id, "level": set.level, "left_out": set.left_out});
    let mut answer = match app.change_set_fits(&set.id) {
        Ok(fits) => {
            let odd = |fit: &Fit| !matches!(fit.stands, Stands::Fits | Stands::Same);
            let clashes: Vec<Value> = fits.iter().enumerate().filter(|(_, fit)| odd(fit)).map(|(at, fit)| row(at, fit)).collect();
            let wrong = clashes.len();
            data["edits"] = json!(fits.len());
            data["not_as_made"] = clashes.into_iter().take(LISTED).collect();
            let answer = Answer::new(format!("{} edits are put before the owner as one set. Nothing of the owner's is changed.", fits.len()), data);
            match wrong {
                0 => answer,
                n => answer.next(format!("{n} do not go in as they are: not_as_made says which and why, with what the owner's level says now. The owner chooses on each clash; tell them what yours is for.")),
            }
        }
        // Another level is open there meanwhile.
        Err(why) => {
            data["not_compared"] = json!(why);
            Answer::new("The set is put before the owner. It was not compared with their level.", data)
        }
    };
    if set.left_out > 0 {
        answer = answer.next(format!("{} steps you made in the copy with call are not in the set: only what change makes is.", set.left_out));
    }
    Ok(answer.next("Accepting it is the owner's, in the Review panel. Tell them what is in it and stop; call review.wait answers their verdict."))
}

/// A set as it stands now.
fn read(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?;
    let set = app.change_set(id).map_err(|why| err(code::INVALID_PARAMS, why))?;
    app.sync_reviews();
    let item = app.reviews.items().iter().rev().find(|item| item.target == Some(Target::ChangeSet(id.to_owned())));
    let (review, state) = (item.map(|item| item.id), item.map_or(State::Discarded, |item| item.state));
    let comment = item.and_then(|item| item.comment.clone());
    let mut out = json!({"id": id, "title": set.title, "level": set.level, "package": set.package, "review": review, "state": state.name(), "comment": comment, "left_out": set.left_out, "edits": set.entries.len()});
    if state.closed() {
        return Ok(out);
    }
    match app.change_set_fits(id) {
        Ok(fits) => {
            out["summary"] = json!(summary(&fits));
            out["rows"] = fits.iter().enumerate().map(|(at, fit)| row(at, fit)).collect();
        }
        Err(why) => out["not_compared"] = json!(why),
    }
    Ok(out)
}

/// The owner's choice on one clash.
fn take(app: &mut App, p: &P) -> Reply {
    let id = p.str("id")?.to_owned();
    app.change_set_take(&id, p.usize("row")?, p.bool("take")?).map_err(|why| err(code::INVALID_PARAMS, why))?;
    read(app, p)
}
