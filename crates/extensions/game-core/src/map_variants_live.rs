//! The signed-in player's Live map variants, fetched into `live/` beside
//! the saved ones (docs/extensions/forge/forge-map-variants-files.md,
//! "Live"), as the game variants are (`crate::game_variants::refresh_live`):
//! the list from `GET /v1/accounts/{xuid}/map-variants`, then each
//! document the store lacks. The fetch runs on a thread of its own, one at
//! a time; offline or signed out it logs why and the store keeps what it
//! had. The browser keeps no map variant files, so it fetches nothing.

use std::path::PathBuf;
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use forge::files::variants;
use live_hle::game_variants::FetchError;
use live_hle::map_variants::LiveMapVariant;

/// How long the list may take.
pub const LIST_WAIT: Duration = Duration::from_secs(5);
/// How long one document may take.
pub const DOCUMENT_WAIT: Duration = Duration::from_secs(5);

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
        if variants::has_live(data, &v.base_map, &v.id) {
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
        let row = LiveMapVariant { id: id.clone(), name: "Castle".into(), base_map: "fixture".into() };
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

    #[test]
    fn offline_or_a_wrong_document_keeps_nothing() {
        let data = temp("offline");
        let list = |_| Err(FetchError::Offline);
        assert_eq!(refresh_from(&data, list, |_, _| Err(FetchError::Offline)), 0);
        let d = doc("Castle");
        let id = d.id().unwrap().to_string();
        let row = LiveMapVariant { id: id.clone(), name: "Castle".into(), base_map: "fixture".into() };
        // Another document than the one asked for is not kept.
        let other = doc("Keep").canonical_json().unwrap().into_bytes();
        assert_eq!(refresh_from(&data, |_| Ok(vec![row.clone()]), |_, _| Ok(other.clone())), 0);
        assert!(!variants::has_live(&data, "fixture", &id));
        let _ = std::fs::remove_dir_all(&data);
    }
}
