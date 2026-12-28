//! Firefight's built-in maps on the page (docs/apps/web-runtime/web-forge.md,
//! "Firefight"). The desktop builds them on a thread when the game starts; a
//! page asks its worker for the ones that are missing the first time a lobby
//! is a Firefight lobby ([`take_ask`], done by `h2_web::firefight_maps`), puts
//! the answer in `<data>/maps/firefight-*` and makes the map list again
//! ([`answer`]). The lobby says it is preparing them until then
//! (`game::lobby_start::KitBuild`).

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use content::store;
use firefight_kit::builtin::{self, Target};
use game::lobby_start::{self, Mode};
use serde::{Deserialize, Serialize};

use crate::forge::{Part, put_at};

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
enum Ask {
    /// The kits of `maps`: built-in ones and the Map Pack's.
    Kits { maps: Vec<String> },
}

/// What the worker answers: the kits, their files one after another in the
/// page's file, and a line for each that could not be made.
#[derive(Debug, Deserialize)]
pub struct Kits {
    #[serde(default)]
    kits: Vec<Kit>,
    #[serde(default)]
    failures: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Kit {
    map: String,
    stamp: String,
    files: Vec<Part>,
}

/// The kits the page's worker is to make (JSON): once in a visit, when the
/// lobby turns to Firefight and one is missing or stale. One that could not
/// be made is asked for again at the next visit.
pub fn take_ask(data: &Path) -> Option<String> {
    static ASKED: AtomicBool = AtomicBool::new(false);
    if lobby_start::mode() != Mode::Firefight || ASKED.swap(true, Ordering::Relaxed) {
        return None;
    }
    let ask = missing(data, &crate::levels::pack_names())?;
    lobby_start::kit_build_started();
    Some(ask)
}

/// The ask for the missing kits, of the built-in maps and of `pack`, the maps
/// of the visitor's Map Pack: the builder makes theirs with no layout of ours,
/// as `h2 firefight kit MAP` does.
fn missing(data: &Path, pack: &[String]) -> Option<String> {
    let kits = store::maps_dir(data);
    let pack: Vec<_> = pack.iter()
        .map(|map| Target { map, config: firefight_kit::Config::default(), layout_hash: 0 })
        .collect();
    let maps: Vec<String> = builtin::pending(&kits).into_iter()
        .chain(builtin::pending_with(&pack, &kits))
        .map(str::to_owned)
        .collect();
    (!maps.is_empty()).then(|| serde_json::to_string(&Ask::Kits { maps }).ok()).flatten()
}

/// The worker's answer: the kits in the maps folder and in the map list, and
/// the lobby told. `read` reads the page's file.
pub fn answer(data: &Path, made: Kits, read: &mut dyn FnMut(u64, &mut [u8]) -> io::Result<usize>) {
    let failures = put(data, made, read);
    // The lobby looks for a kit map in the list when it hears.
    crate::levels::publish();
    crate::levels::sync_data();
    lobby_start::kit_build_finished(failures);
}

/// Puts the kits in the maps folder; the lines of the ones that failed.
fn put(data: &Path, made: Kits, read: &mut dyn FnMut(u64, &mut [u8]) -> io::Result<usize>) -> Vec<String> {
    let maps = store::maps_dir(data);
    let mut failures = made.failures;
    let mut at = 0;
    for Kit { map, stamp, files } in made.kits {
        let from = at;
        at += files.iter().map(|f| f.len).sum::<u64>();
        if !builtin::MAPS.contains(&map.as_str()) && !content::map_pack::MAPS.iter().any(|(m, _)| *m == map) {
            failures.push(format!("{map:?} is not a map Firefight has a kit for"));
            continue;
        }
        // The stamp goes first and comes back last: a kit that stopped part
        // way is made again.
        let stamp_at = builtin::stamp_path(&maps, &map);
        let _ = hostfs::remove_file(&stamp_at);
        let done = put_at(&maps.join(builtin::package_dir(&map)), &files, from, read)
            .and_then(|()| hostfs::write(&stamp_at, stamp.as_bytes()));
        if let Err(e) = done {
            failures.push(format!("{map}: not kept in this browser: {e}"));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(bytes: &'static [u8]) -> impl FnMut(u64, &mut [u8]) -> io::Result<usize> {
        move |at, buf| {
            let rest = bytes.get(at as usize..).unwrap_or_default();
            let n = rest.len().min(buf.len());
            buf[..n].copy_from_slice(&rest[..n]);
            Ok(n)
        }
    }

    #[test]
    fn the_kits_go_in_the_maps_folder_with_their_stamps_last() {
        let data = tempfile::tempdir().unwrap();
        let made: Kits = serde_json::from_str(
            r#"{"kits":[
                {"map":"lockout","stamp":"a","files":[{"name":"manifest.toml","len":3},{"name":"kit.ppf","len":2}]},
                {"map":"../x","stamp":"b","files":[{"name":"manifest.toml","len":1}]},
                {"map":"midship","stamp":"c","files":[{"name":"manifest.toml","len":4}]},
                {"map":"zanzibar","stamp":"d","files":[{"name":"manifest.toml","len":9}]}
            ],"failures":["Ascension: 6 KB over, sectors"]}"#,
        ).unwrap();
        let failures = put(data.path(), made, &mut read(b"onepp-four"));
        let maps = data.path().join("maps");
        let text = |p: &str| std::fs::read_to_string(maps.join(p)).ok();
        assert_eq!(text("firefight-lockout/manifest.toml").as_deref(), Some("one"));
        assert_eq!(text("firefight-lockout/kit.ppf").as_deref(), Some("pp"));
        assert_eq!(text(".firefight-kit-lockout.stamp").as_deref(), Some("a"));
        assert_eq!(text("firefight-midship/manifest.toml").as_deref(), Some("four"));
        assert_eq!(text(".firefight-kit-zanzibar.stamp"), None, "its file ended early");
        assert_eq!(failures.len(), 3, "{failures:?}");
        assert_eq!(failures[0], "Ascension: 6 KB over, sectors");
        assert!(failures[1].contains("not a map Firefight has a kit for") && failures[2].starts_with("zanzibar"));
    }

    #[test]
    fn an_empty_maps_folder_misses_every_built_in_kit() {
        let data = tempfile::tempdir().unwrap();
        let asked = |pack: &[String]| -> serde_json::Value { serde_json::from_str(&missing(data.path(), pack).unwrap()).unwrap() };
        let ask = asked(&[]);
        assert_eq!(ask["kind"], "kits");
        assert_eq!(ask["maps"].as_array().unwrap().len(), builtin::MAPS.len());
        assert_eq!(ask["maps"][0], "coagulation");
        // With the Map Pack's disc, its maps after them.
        assert_eq!(asked(&["turf".into()])["maps"][builtin::MAPS.len()], "turf");
    }
}
