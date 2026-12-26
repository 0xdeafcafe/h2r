//! The signed-in player's Live map variants, fetched into `live/` beside
//! the saved ones (docs/extensions/forge/forge-map-variants-files.md,
//! "Live"), as the game variants are (`crate::game_variants::refresh_live`):
//! the list from `GET /v1/accounts/{xuid}/map-variants`, then each
//! document the store lacks. The fetch runs on a thread of its own, one at
//! a time; offline or signed out it logs why and the store keeps what it
//! had. The browser keeps no map variant files, so it fetches nothing.
//!
//! **The other way.** A Live lobby whose leader picks a variant names it in
//! its session, so its members must be able to fetch it: [`share_pick`]
//! uploads it unlisted, unless Live has it; a server that lists it all the
//! same has it deleted, and the lobby says so ([`share_line`]). [`upload`] puts one in the
//! player's list (Forge's **Upload to Xbox Live**). [`document`] gives a
//! member's `MapGate` the document from this machine's store first.

use std::path::PathBuf;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use forge::files::variants;
use live_hle::game_variants::FetchError;
use live_hle::map_variants::LiveMapVariant;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use timeline::host_clock::Instant;

/// How long the list may take.
pub const LIST_WAIT: Duration = Duration::from_secs(5);
/// How long one document may take.
pub const DOCUMENT_WAIT: Duration = Duration::from_secs(5);

/// How long an upload may take.
pub const UPLOAD_WAIT: Duration = Duration::from_secs(15);
/// How long after a failed upload the lobby's pick is tried again.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
const SHARE_AGAIN: Duration = Duration::from_secs(30);

static LIVE: Mutex<Option<Arc<live_hle::Hle>>> = Mutex::new(None);
static DATA: OnceLock<PathBuf> = OnceLock::new();
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
static REFRESHING: AtomicBool = AtomicBool::new(false);

/// Gives the fetch its Live client and the data root (`<data>`, whose
/// `map-variants/<map>/live/` holds the fetched files). With no data root
/// there is nothing to fetch into. An install with a data root (the
/// boot's) binds its Live client over any before it; one without (a
/// registry made only for its plan, `crate::game_variants::Bound`) only
/// when none is bound.
pub fn install(data_root: &std::path::Path, live: Option<&Arc<live_hle::Hle>>) {
    let on_disk = !data_root.as_os_str().is_empty();
    {
        let mut bound = LIVE.lock().unwrap_or_else(|e| e.into_inner());
        if on_disk || bound.is_none() {
            *bound = live.cloned();
        }
    }
    if on_disk {
        let _ = DATA.set(data_root.to_owned());
    }
}

/// Asks Live for the signed-in player's map variants and keeps the ones
/// `live/` lacks, on a thread of its own; one at a time.
pub fn refresh_live() {
    let Some(hle) = LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone() else {
        return;
    };
    refresh_from_live(hle);
}

/// [`refresh_live`] from `hle` (the client a player signed in on,
/// `crate::game_variants::on_sign_in`).
#[cfg_attr(all(target_arch = "wasm32", target_os = "unknown"), allow(unused_variables))]
pub fn refresh_from_live(hle: Arc<live_hle::Hle>) {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let Some(data) = DATA.get().cloned() else {
            return;
        };
        if REFRESHING.swap(true, Ordering::SeqCst) {
            return;
        }
        let spawned = std::thread::Builder::new()
            .name("h2-map-variants-live".into())
            .spawn(move || {
                refresh_from(
                    &data,
                    |w| hle.my_map_variants(w),
                    |id, w| hle.fetch_map_variant(id, w),
                );
                REFRESHING.store(false, Ordering::SeqCst);
            });
        if spawned.is_err() {
            REFRESHING.store(false, Ordering::SeqCst);
        }
    }
}

/// [`refresh_live`]'s body over any list and fetch (tests pass fakes).
/// Returns how many variants are new in `live/`.
pub fn refresh_from(
    data: &std::path::Path,
    list: impl Fn(Duration) -> Result<Vec<LiveMapVariant>, FetchError>,
    fetch: impl Fn(&str, Duration) -> Result<Vec<u8>, FetchError>,
) -> usize {
    let listed = match list(LIST_WAIT) {
        Ok(v) => v,
        Err(why) => {
            logging::info!(target: "map_variants", "no Live map variants this time: {why}");
            return 0;
        }
    };
    let mut added = 0;
    for v in &listed {
        // One of the player's own a lobby was played on: the file is here
        // already, and the site is where it is deleted.
        if v.unlisted || variants::has_live(data, &v.base_map, &v.id) {
            continue;
        }
        let kept = fetch(&v.id, DOCUMENT_WAIT)
            .map_err(|why| why.to_string())
            .and_then(|bytes| variants::put_live(data, &bytes, Some(&v.id)).map_err(|e| e.to_string()));
        match kept {
            Ok(new) => added += usize::from(new),
            Err(why) => logging::warn!(target: "map_variants", "Live map variant {} left out: {why}", v.name),
        }
    }
    logging::info!(
        target: "map_variants", "{} Live map variants of this player, {added} new in live/",
        listed.len()
    );
    added
}

fn live() -> Option<Arc<live_hle::Hle>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether a player is signed in to a Live that can take an upload.
pub fn can_upload() -> bool {
    live().is_some_and(|hle| hle.can_upload())
}

/// Publishes a saved variant in the signed-in player's list and keeps the
/// copy a sign-in would have fetched, so it reads as on Live. Waits up to
/// [`UPLOAD_WAIT`]: call it off the game thread.
pub fn upload(doc: &forge_doc::ForgeDoc) -> Result<(), FetchError> {
    let hle = live().ok_or(FetchError::Offline)?;
    upload_with(doc, DATA.get().map(PathBuf::as_path), |text| {
        hle.upload_map_variant(text, UPLOAD_WAIT)
    })
}

/// [`upload`]'s body over any Live client (tests pass a fake).
pub fn upload_with(
    doc: &forge_doc::ForgeDoc,
    data: Option<&std::path::Path>,
    send: impl Fn(&str) -> Result<LiveMapVariant, FetchError>,
) -> Result<(), FetchError> {
    let text = doc.canonical_json().map_err(|e| FetchError::Server(e.to_string()))?;
    let v = send(&text)?;
    if let Some(data) = data
        && let Err(e) = variants::put_live(data, text.as_bytes(), Some(&v.id))
    {
        logging::warn!(target: "map_variants", "{} is on Live, but its copy here was not kept: {e}", v.name);
    }
    Ok(())
}

/// The document a session's variant is built from, when this machine's
/// store has it (`live_hle::maps::MapGate::on_document`).
pub fn document(v: &live_proto::map_variants::MapVariant) -> Option<Vec<u8>> {
    let id = v.id.parse().ok()?;
    let doc = variants::by_id(DATA.get()?, &v.base_map, &id)?;
    doc.canonical_json().ok().map(String::into_bytes)
}

/// The lobby's Live session is about to name the pick: uploads it unlisted
/// on a thread of its own, once a pick. A failure is logged and tried
/// again while the session stands; until then a member is refused by name.
/// One the server listed for everyone is not tried again.
pub fn share_pick() {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let Some(hle) = live() else { return };
        let Some(pick) = crate::map_variant::picked() else {
            return;
        };
        let Some(id) = pick.id else { return };
        {
            let mut held = SHARED.lock().unwrap_or_else(|e| e.into_inner());
            if !Shared::claim(&mut held, id, Instant::now()) {
                return;
            }
        }
        let name = pick.name.clone();
        let started = std::thread::Builder::new()
            .name("h2-map-variant-share".into())
            .spawn(move || {
                let send = |id: &str, text: &str| hle.share_map_variant(id, text, UPLOAD_WAIT);
                shared(id, &pick.name, share_with(&pick, send));
            });
        if let Err(e) = started {
            shared(id, &name, Err(NotShared::here(e)));
        }
    }
}

/// The try to share the pick that builds `id` ended.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn shared(id: content::MapId, name: &str, ended: Result<(), NotShared>) {
    match &ended {
        Ok(()) => logging::info!(target: "map_variants", "{name} is on Live for the lobby"),
        Err(e) => logging::warn!(target: "map_variants", "{name} is not on Live for the lobby: {}", e.why),
    }
    let mut held = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = held.as_mut().filter(|s| s.id == id) {
        s.end(ended, Instant::now());
    }
}

/// The pick shared last.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
struct Shared {
    id: content::MapId,
    /// When to try again, if that failed.
    again: Option<Instant>,
    /// What the lobby says of a failure.
    line: Option<String>,
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl Shared {
    /// Whether a try to share `id` starts at `now`: not while one runs, nor
    /// after one that worked, nor before a failed one is due again.
    fn claim(held: &mut Option<Shared>, id: content::MapId, now: Instant) -> bool {
        if held.as_ref().is_some_and(|s| s.id == id && s.again.is_none_or(|at| now < at)) {
            return false;
        }
        // The line of a try that failed stands until the next one ends.
        let line = held.take().filter(|s| s.id == id).and_then(|s| s.line);
        *held = Some(Shared { id, again: None, line });
        true
    }

    /// The try ended at `now`.
    fn end(&mut self, ended: Result<(), NotShared>, now: Instant) {
        self.again = ended.as_ref().err().filter(|e| e.again).map(|_| now + SHARE_AGAIN);
        self.line = ended.err().and_then(|e| e.line);
    }
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

/// Why the pick that builds `id` is not on Live for the lobby's members, for
/// the lobby's status line.
#[cfg_attr(all(target_arch = "wasm32", target_os = "unknown"), allow(unused_variables))]
pub fn share_line(id: &content::MapId) -> Option<String> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        shared.as_ref().filter(|s| s.id == *id)?.line.clone()
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        None
    }
}

/// Why a pick is not on Live for its lobby.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotShared {
    /// For the log.
    pub why: String,
    /// The lobby's sentence, when the server refused it.
    pub line: Option<String>,
    /// Another try could end otherwise.
    pub again: bool,
}

impl NotShared {
    fn here(why: impl ToString) -> NotShared {
        NotShared { why: why.to_string(), line: None, again: true }
    }

    fn live(name: &str, e: FetchError) -> NotShared {
        let line = match &e {
            FetchError::Listed(None) => Some(format!("Live would not keep {name} private, so it was deleted there.")),
            FetchError::Listed(Some(_)) => Some(format!("Live listed {name} for everyone. Delete it on the Live site.")),
            FetchError::Server(said) => Some(format!("{name} is not on Live: {}.", said.trim_end_matches('.'))),
            _ => None,
        };
        NotShared { why: e.to_string(), line, again: !matches!(e, FetchError::Listed(_)) }
    }
}

/// [`share_pick`]'s body over any Live client. The document is the one in
/// the pick's package, which the session names: the store's file may have
/// been saved again since the pick.
pub fn share_with(
    pick: &crate::map_variant::Picked,
    send: impl Fn(&str, &str) -> Result<LiveMapVariant, FetchError>,
) -> Result<(), NotShared> {
    let crate::map_variant::Prep::Ready(dir) = &pick.prep else {
        return Err(NotShared::here("it is not built"));
    };
    let doc = crate::map_variant::document_in(dir)
        .map_err(|e| NotShared::here(e.sentence))?
        .ok_or_else(|| NotShared::here("its package holds no document"))?;
    let id = doc.id().map_err(NotShared::here)?.to_string();
    let text = doc.canonical_json().map_err(NotShared::here)?;
    send(&id, &text).map(|_| ()).map_err(|e| NotShared::live(&pick.name, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(title: &str) -> forge_doc::ForgeDoc {
        use forge_doc::{BuilderVersions, ForgeDoc, MapRef, Sha256};
        ForgeDoc {
            format: forge_doc::FORMAT,
            builder: BuilderVersions::CURRENT,
            base: MapRef { map: "fixture".into(), sha256: Sha256([0x11; 32]) },
            sources: vec![],
            title: title.into(),
            author: "Maker".into(),
            description: String::new(),
            recipes: vec![],
            imports: vec![],
            ops: vec![],
            expect: None,
            waves: None,
        }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("h2-map-variants-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_players_list_is_fetched_into_live_once() {
        let data = temp("fetch");
        let d = doc("Castle");
        let (id, text) = (d.id().unwrap().to_string(), d.canonical_json().unwrap());
        let row = LiveMapVariant { id: id.clone(), name: "Castle".into(), base_map: "fixture".into(), unlisted: false };
        let asked = std::sync::Mutex::new(0);
        let list = |_| Ok(vec![row.clone()]);
        let fetch = |got: &str, _| {
            *asked.lock().unwrap() += 1;
            assert_eq!(got, id);
            Ok(text.clone().into_bytes())
        };
        assert_eq!(refresh_from(&data, list, fetch), 1);
        assert!(variants::has_live(&data, "fixture", &id));
        // The next sign-in finds it there and asks for nothing.
        assert_eq!(refresh_from(&data, list, fetch), 0);
        assert_eq!(*asked.lock().unwrap(), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Upload to Xbox Live sends the document itself and leaves it as the
    /// next sign-in would have.
    #[test]
    fn an_upload_is_kept_as_a_live_copy() {
        let data = temp("upload");
        let d = doc("Castle");
        let (id, text) = (d.id().unwrap().to_string(), d.canonical_json().unwrap());
        let row = LiveMapVariant { id: id.clone(), name: "Castle".into(), base_map: "fixture".into(), unlisted: false };
        assert_eq!(upload_with(&d, Some(&data), |_| Err(FetchError::Offline)), Err(FetchError::Offline));
        assert!(!variants::has_live(&data, "fixture", &id));
        let send = |sent: &str| {
            assert_eq!(sent, text);
            Ok(row.clone())
        };
        assert_eq!(upload_with(&d, Some(&data), send), Ok(()));
        assert!(variants::has_live(&data, "fixture", &id));
        let _ = std::fs::remove_dir_all(&data);
    }

    /// The player's own variant that a lobby was played on is in their list,
    /// to delete on the site, and is not fetched back beside the file it is.
    #[test]
    fn an_unlisted_variant_is_not_fetched() {
        let data = temp("unlisted");
        let row = LiveMapVariant { id: "ab".repeat(32), name: "Castle".into(), base_map: "fixture".into(), unlisted: true };
        let fetch = |_: &str, _| -> Result<Vec<u8>, FetchError> { panic!("asked for an unlisted variant") };
        assert_eq!(refresh_from(&data, |_| Ok(vec![row.clone()]), fetch), 0);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A server that lists a private upload is not asked again, and the lobby
    /// says what became of it. One out of reach is, and the lobby says nothing.
    #[test]
    fn a_refused_share_says_why_and_whether_it_is_tried_again() {
        let e = NotShared::live("Castle", FetchError::Listed(None));
        assert!(!e.again);
        assert_eq!(e.line.as_deref(), Some("Live would not keep Castle private, so it was deleted there."));
        let e = NotShared::live("Castle", FetchError::Listed(Some("busy".into())));
        assert_eq!((e.again, e.line.as_deref()), (false, Some("Live listed Castle for everyone. Delete it on the Live site.")));
        let e = NotShared::live("Castle", FetchError::Server("Castle was taken down by an admin".into()));
        assert_eq!((e.again, e.line.as_deref()), (true, Some("Castle is not on Live: Castle was taken down by an admin.")));
        assert_eq!(NotShared::live("Castle", FetchError::Offline).line, None);
    }

    /// A pick is shared once. A try that fails, one whose thread did not
    /// start included, is due again later, and a refusal for good never is.
    #[test]
    fn a_failed_share_is_tried_again_later() {
        let (id, now) = (content::MapId([7; 32]), Instant::now());
        let later = now + SHARE_AGAIN;
        let mut held = None;
        assert!(Shared::claim(&mut held, id, now));
        assert!(!Shared::claim(&mut held, id, later), "one runs");
        held.as_mut().unwrap().end(Err(NotShared::here("no thread")), now);
        assert!(!Shared::claim(&mut held, id, now));
        assert!(Shared::claim(&mut held, id, later));
        held.as_mut().unwrap().end(Err(NotShared::live("Castle", FetchError::Listed(None))), now);
        assert!(!Shared::claim(&mut held, id, later));
        assert!(held.as_ref().unwrap().line.is_some());
        // Another pick starts afresh.
        assert!(Shared::claim(&mut held, content::MapId([8; 32]), now));
        assert_eq!(held.as_ref().unwrap().line, None);
        held.as_mut().unwrap().end(Ok(()), now);
        assert!(!Shared::claim(&mut held, content::MapId([8; 32]), later));
    }

    #[test]
    fn offline_or_a_wrong_document_keeps_nothing() {
        let data = temp("offline");
        let list = |_| Err(FetchError::Offline);
        assert_eq!(refresh_from(&data, list, |_, _| Err(FetchError::Offline)), 0);
        let d = doc("Castle");
        let id = d.id().unwrap().to_string();
        let row = LiveMapVariant { id: id.clone(), name: "Castle".into(), base_map: "fixture".into(), unlisted: false };
        // Another document than the one asked for is not kept.
        let other = doc("Keep").canonical_json().unwrap().into_bytes();
        assert_eq!(refresh_from(&data, |_| Ok(vec![row.clone()]), |_, _| Ok(other.clone())), 0);
        assert!(!variants::has_live(&data, "fixture", &id));
        let _ = std::fs::remove_dir_all(&data);
    }
}
