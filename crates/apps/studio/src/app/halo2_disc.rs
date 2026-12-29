//! The Halo 2 disc a source with no `default.xbe` or shared maps of its
//! own falls back on (`App::set_halo2_fallback`): a Halo 1 level card's
//! built map sits alone in the cache, yet needs the executable's scene
//! palette and, for the Halo 2 tags it carries, Halo 2's shared maps
//! (docs/games/h1/level-cards.md, "How it works").
//!
//! The disc is given as an image, an extracted disc folder (its
//! `default.xbe` at the root, its maps in `maps/`), a folder of maps, or
//! the `default.xbe` itself.

use std::path::{Path, PathBuf};

use editor_core::MapSource;

impl super::App {
    /// Disc used by Play and simulation: the visible source, the last retail
    /// source retained across a derived-map open, then configured discovery.
    pub(crate) fn play_disc(&self) -> Option<PathBuf> {
        self.source.as_ref().and_then(source_disc)
            .or_else(|| self.halo2_fallback.as_deref().and_then(launch_path))
            .or_else(|| editor_core::default_disc(None))
    }

    /// Where the open level's renderer looks for the Halo 2 executable, in
    /// order: the visible source, then the retail source kept for a map
    /// that has none.
    pub(crate) fn halo2_sources(&self) -> Vec<PathBuf> {
        let opened = self.source.as_ref().and_then(|source| match source {
            MapSource::Disc(disc) => Some(disc.path().to_owned()),
            MapSource::Folder(dir) => Some(dir.clone()),
            MapSource::Loose(file) => file.parent().map(Path::to_owned),
        });
        opened.into_iter().chain(self.halo2_fallback.clone()).collect()
    }

    /// The game's executable, where it was read and its bytes: the open
    /// source's, else the kept disc's. A map opened from a file of its own
    /// has none beside it.
    pub(crate) fn game_executable(&self) -> Result<(String, Vec<u8>), String> {
        let source = self.source.as_ref().ok_or("no disc image or folder of maps is open")?;
        source.executable().map_err(|why| format!("{why:#}")).or_else(|why| self.halo2_fallback.as_deref().map_or(Err(why), executable))
    }

    /// Where a worker reads that executable from ([`executable`]).
    pub(crate) fn executable_source(&self) -> Option<PathBuf> {
        let source = self.source.as_ref()?;
        match (source, &self.halo2_fallback) {
            (MapSource::Loose(file), Some(disc)) if file.parent().and_then(xbe_in).is_none() => Some(disc.clone()),
            _ => Some(source.path().to_path_buf()),
        }
    }
}

/// A direct source's playable image or extracted disc root. This is separate
/// from fallback resolution so a loose map is never labelled a retail map
/// merely because its shared data comes from a retained disc.
pub(crate) fn source_disc(source: &MapSource) -> Option<PathBuf> {
    let maps = match source {
        MapSource::Disc(disc) => return Some(disc.path().to_owned()),
        MapSource::Folder(dir) => dir.as_path(),
        MapSource::Loose(file) => file.parent()?,
    };
    extracted_root(maps)
}

fn extracted_root(path: &Path) -> Option<PathBuf> {
    if xbe_in(path).is_some() { return Some(path.to_owned()); }
    if !path.file_name()?.eq_ignore_ascii_case("maps") { return None; }
    let root = path.parent()?;
    let root = if root.as_os_str().is_empty() { Path::new(".") } else { root };
    xbe_in(root).map(|_| root.to_owned())
}

fn launch_path(path: &Path) -> Option<PathBuf> {
    if is_xbe(path) { return path.parent().and_then(extracted_root); }
    if path.is_dir() { extracted_root(path) } else { Some(path.to_owned()) }
}

fn is_xbe(p: &Path) -> bool {
    p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("default.xbe"))
}

/// The file `default.xbe` directly in `dir`, any case.
fn xbe_in(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.is_file() && is_xbe(p))
}

/// The game's executable on `disc`, as `MapSource::executable` gives it:
/// where it was read and its bytes.
pub fn executable(disc: &Path) -> Result<(String, Vec<u8>), String> {
    let found = if disc.is_file() && is_xbe(disc) {
        Some(disc.to_owned())
    } else if disc.is_dir() {
        // The disc's root, or its `maps` folder.
        xbe_in(disc).or_else(|| disc.parent().and_then(xbe_in))
    } else {
        None
    };
    match found {
        Some(p) => std::fs::read(&p).map(|b| (p.display().to_string(), b)).map_err(|e| format!("read {}: {e}", p.display())),
        None if disc.is_dir() || is_xbe(disc) => Err(format!("no default.xbe in {}", disc.display())),
        None => MapSource::open(disc).and_then(|s| s.executable()).map_err(|e| format!("{e:#}")),
    }
}

/// Where the Halo 2 shared maps are on `disc`: the folder of maps, or the
/// image (the two places `scenario_edit::geometry::shared_sources` reads).
pub fn shared(disc: &Path) -> Option<PathBuf> {
    let root = if is_xbe(disc) { disc.parent()? } else { disc };
    if !root.is_dir() {
        return Some(root.to_owned());
    }
    let maps = root.join("maps");
    Some(if maps.is_dir() { maps } else { root.to_owned() })
}

/// Whether a shared map sits beside the loose map `file`.
pub fn has_shared_beside(file: &Path) -> bool {
    let Some(dir) = file.parent() else { return false };
    ["shared", "single_player_shared", "mainmenu"].iter().any(|n| dir.join(format!("{n}.map")).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("halo2-disc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn an_extracted_disc_gives_its_executable_and_its_maps_folder() {
        let d = dir("extracted");
        std::fs::create_dir(d.join("maps")).unwrap();
        std::fs::write(d.join("Default.XBE"), b"xbe").unwrap();
        assert_eq!(executable(&d).unwrap().1, b"xbe");
        assert_eq!(shared(&d), Some(d.join("maps")));
        // The executable itself names the same disc.
        assert_eq!(executable(&d.join("Default.XBE")).unwrap().1, b"xbe");
        assert_eq!(shared(&d.join("Default.XBE")), Some(d.join("maps")));
        // The maps folder reaches the executable above it.
        assert_eq!(executable(&d.join("maps")).unwrap().1, b"xbe");
        assert_eq!(shared(&d.join("maps")), Some(d.join("maps")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_folder_without_an_executable_says_so() {
        let d = dir("bare");
        let why = executable(&d).unwrap_err();
        assert!(why.contains("no default.xbe"), "{why}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn an_image_is_its_own_shared_place() {
        let image = Path::new("/nonexistent/halo2.iso");
        assert_eq!(shared(image), Some(image.to_owned()));
    }

    #[test]
    fn play_prefers_the_visible_disc_then_retained_image_and_normalizes_extracted_sources() {
        let d = dir("play-source");
        let maps = d.join("Maps");
        std::fs::create_dir(&maps).unwrap();
        let xbe = d.join("DEFAULT.XBE");
        std::fs::write(&xbe, b"invented").unwrap();
        assert_eq!(launch_path(&maps), Some(d.clone()));
        assert_eq!(launch_path(&xbe), Some(d.clone()));
        assert_eq!(launch_path(&d), Some(d.clone()));
        let image = d.join("retained.iso");
        std::fs::write(&image, b"image path fixture").unwrap();
        let mut app = super::super::App::new();
        app.set_halo2_fallback(Some(image.clone()));
        app.source = Some(MapSource::Folder(maps));
        assert_eq!(app.play_disc(), Some(d.clone()));
        app.source = Some(MapSource::Loose(d.join("derived/example.map")));
        assert_eq!(app.play_disc(), Some(image));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn shared_maps_beside_a_map_are_found() {
        let d = dir("beside");
        let map = d.join("a10.map");
        assert!(!has_shared_beside(&map));
        std::fs::write(d.join("shared.map"), b"").unwrap();
        assert!(has_shared_beside(&map));
        let _ = std::fs::remove_dir_all(&d);
    }
}
