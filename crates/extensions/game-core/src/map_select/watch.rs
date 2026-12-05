//! Map packages written while the game runs (docs/extensions/game/map-select.md,
//! "Custom Maps"): Studio saves a map under `<data>/maps/<dir>/` and the
//! running game lists it, without a restart.
//!
//! - [`Fingerprint`] is what the list depends on in that folder: each
//!   package directory with its manifest's length and change time. A
//!   package's files land before its manifest (`content::store`), so a
//!   changed manifest is a finished write.
//! - [`Watch`] decides from one poll to the next: refresh when the folder
//!   differs from what the list was last read from and held still for one
//!   poll, so a writer between its two manifest writes is waited out.
//! - [`watch_packages`] polls once a [`PERIOD`] on a thread of its own and
//!   runs [`super::publish_packages`]: the offers installed again, the
//!   catalogue read again, the VFS's map packages reloaded. The next
//!   Select Map lists the change; an edited map loads its new version at
//!   its next load.
//! - `maps.rescan` ([`super::install_agent`]) refreshes at once, for a
//!   writer that knows it just wrote (Studio after a build).

use std::path::Path;
use std::time::{Duration, SystemTime};

use content::manifest::MANIFEST_FILE;

/// How often the watcher looks at the maps folder.
pub const PERIOD: Duration = Duration::from_secs(1);

/// The maps folder as the map list sees it: each package directory (one
/// with a manifest) by name, with its manifest's length and change time,
/// sorted. One directory read and a stat a package.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fingerprint(Vec<(String, u64, Option<SystemTime>)>);

impl Fingerprint {
    pub fn read(maps: &Path) -> Fingerprint {
        let mut packages: Vec<_> = std::fs::read_dir(maps)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') {
                    return None;
                }
                let m = std::fs::metadata(e.path().join(MANIFEST_FILE)).ok()?;
                Some((name, m.len(), m.modified().ok()))
            })
            .collect();
        packages.sort();
        Fingerprint(packages)
    }

    /// How many packages it names.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The watcher's state: the folder as the list was last read from it, and
/// as the last poll saw it.
#[derive(Debug, Default)]
pub struct Watch {
    installed: Option<Fingerprint>,
    last: Option<Fingerprint>,
}

impl Watch {
    /// The list was read from the folder as `seen`.
    pub fn installed(&mut self, seen: Fingerprint) {
        self.installed = Some(seen);
    }

    /// One poll: whether the list must be read again now. True when the
    /// folder differs from what was installed and is as the last poll saw
    /// it. The first poll after boot or a refresh only looks.
    pub fn poll(&mut self, now: Fingerprint) -> bool {
        let settled = self.last.as_ref() == Some(&now);
        let changed = self.installed.as_ref() != Some(&now);
        self.last = Some(now);
        settled && changed && self.installed.is_some()
    }
}

/// One poll of the maps folder by the boot's sources: whether to refresh.
pub(super) fn poll() -> bool {
    let Some(sources) = super::SOURCES.get() else {
        return false;
    };
    let now = Fingerprint::read(&sources.maps_dir());
    super::lock(&sources.watch).poll(now)
}

/// Start the watcher, once: a thread polling `<data>/maps` every
/// [`PERIOD`] and publishing what changed ([`super::publish_packages`]).
/// It does nothing until the boot prepared the catalogue and gave the
/// VFS's rescan ([`super::publish_ready`]).
pub fn watch_packages(disc: &Path) {
    static STARTED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let disc = disc.to_path_buf();
    let spawned = std::thread::Builder::new()
        .name("map packages watch".into())
        .spawn(move || {
            loop {
                std::thread::sleep(PERIOD);
                if super::publish_ready() && poll() {
                    logging::info!(target: "map_select", "map packages changed on disk");
                    super::publish_packages(&disc);
                }
            }
        });
    if let Err(e) = spawned {
        logging::warn!(target: "map_select", "the map packages watcher did not start ({e})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(maps: &Path, dir: &str, text: &str) {
        std::fs::create_dir_all(maps.join(dir)).unwrap();
        std::fs::write(maps.join(dir).join(MANIFEST_FILE), text).unwrap();
    }

    #[test]
    fn the_fingerprint_follows_packages_and_their_manifests() {
        let maps = std::env::temp_dir().join(format!("h2-map-watch-fp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&maps);
        assert!(Fingerprint::read(&maps).is_empty(), "no folder yet");
        manifest(&maps, "yard", "a");
        // Not packages: a dot directory (the resolver's cache), a folder
        // without a manifest.
        std::fs::create_dir_all(maps.join(".cache")).unwrap();
        std::fs::create_dir_all(maps.join("half")).unwrap();
        let one = Fingerprint::read(&maps);
        assert_eq!(one.len(), 1);
        assert_eq!(Fingerprint::read(&maps), one, "nothing changed");
        manifest(&maps, "yard", "a longer manifest");
        let edited = Fingerprint::read(&maps);
        assert_ne!(edited, one, "an edited manifest");
        manifest(&maps, "snow", "b");
        let two = Fingerprint::read(&maps);
        assert_eq!(two.len(), 2);
        std::fs::remove_dir_all(maps.join("yard")).unwrap();
        assert_ne!(Fingerprint::read(&maps), two, "a removed package");
        std::fs::remove_dir_all(&maps).unwrap();
    }

    fn fp(names: &[&str]) -> Fingerprint {
        Fingerprint(names.iter().map(|n| (n.to_string(), 1, None)).collect())
    }

    #[test]
    fn a_change_is_published_once_it_holds_still_for_a_poll() {
        let mut w = Watch::default();
        // Before the boot read the list: never.
        assert!(!w.poll(fp(&["yard"])));
        assert!(!w.poll(fp(&["yard"])));
        w.installed(fp(&["yard"]));
        assert!(!w.poll(fp(&["yard"])), "as installed");
        // Studio writes a new map: seen, then held still.
        assert!(!w.poll(fp(&["snow", "yard"])), "first sight waits");
        assert!(w.poll(fp(&["snow", "yard"])), "settled: refresh");
        // The refresh read it.
        w.installed(fp(&["snow", "yard"]));
        assert!(!w.poll(fp(&["snow", "yard"])));
        // A writer mid-package: each poll differs, so it waits.
        assert!(!w.poll(fp(&["snow"])));
        assert!(!w.poll(fp(&["snow", "yard2"])));
        assert!(w.poll(fp(&["snow", "yard2"])));
        // Back as installed before a refresh ran: nothing to do.
        assert!(!w.poll(fp(&["snow", "yard"])));
        assert!(!w.poll(fp(&["snow", "yard"])));
    }
}
