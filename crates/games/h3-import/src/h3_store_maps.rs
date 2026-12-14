//! The Halo 3 map files an import reads: the disc's `maps/`, and loose
//! cache version 11 maps beside it (an `h3x/` folder of extra and DLC maps,
//! `h3_map::finder::DLC_SLUG`; docs/games/h3/import.md, "Loose maps").
//!
//! A map is opened by its file name. A loose map is read from its file,
//! every other one from the disc, so a loose map's shared maps
//! (`shared.map`, `campaign.map`) come from the disc. One name cannot be
//! two maps: a loose map named like a disc map, or like another loose map,
//! is refused when the maps are listed ([`Maps::kinds`]).

use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};
use h3_map::disc::{self, DiscMap};
use h3_map::resource::MapSet;
use h3_map::resource_index::ResourceIndex;
use h3_map::H3Map;

use crate::DiscRef;
use crate::h3_store_import::SourceReader;

/// The loose Halo 3 maps of a folder and its immediate subfolders, the
/// ones the level picker lists as `halo3-dlc`.
pub use h3_map::finder::loose_maps;

/// The disc and the loose maps beside it.
#[derive(Clone, Copy)]
pub struct Maps<'a> {
    /// The Halo 3 disc image.
    pub disc: &'a DiscRef,
    /// Loose `.map` files, read in place of none of the disc's.
    pub loose: &'a [PathBuf],
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

impl<'a> Maps<'a> {
    /// The disc's maps only.
    pub fn disc(disc: &'a DiscRef) -> Self {
        Self { disc, loose: &[] }
    }

    /// A new stream on the disc; failing, an error naming it.
    fn stream(&self) -> Result<h1_import::disc::Stream> {
        self.disc.stream().map_err(|e| anyhow!("opening {}: {e}", self.disc.label()))
    }

    /// The loose map whose file name is `file` (`armory.map`), any case.
    pub fn loose_file(&self, file: &str) -> Option<&'a Path> {
        self.loose.iter().find(|p| file_name(p).eq_ignore_ascii_case(file)).map(PathBuf::as_path)
    }

    /// Where map `file` is read from, for messages.
    pub fn label_of(&self, file: &str) -> String {
        self.loose_file(file).map_or_else(|| self.disc.label(), |p| p.display().to_string())
    }

    /// Every map with its header's map type, sorted by stem: the disc's
    /// `maps/*.map` and the loose maps. A loose map named like a disc map
    /// or like another loose map is an error naming both.
    pub fn kinds(&self) -> Result<Vec<DiscMap>> {
        let mut list = disc::map_kinds(self.stream()?)
            .map_err(|e| anyhow!("{}: listing the maps: {e}", self.disc.label()))?;
        let mut seen: Vec<(String, &Path)> = Vec::new();
        for path in self.loose {
            let stem = path.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
            if list.iter().any(|m| m.stem.eq_ignore_ascii_case(&stem)) {
                if let Some((_, other)) = seen.iter().find(|(s, _)| *s == stem) {
                    bail!("{stem}.map is both {} and {}: one name cannot be two maps", other.display(), path.display());
                }
                bail!(
                    "{stem}.map is on the disc {} and in {}: one name cannot be two maps",
                    self.disc.label(),
                    path.display()
                );
            }
            let kind = DiscRef::Path(path.clone())
                .stream()
                .map_err(|e| e.to_string())
                .and_then(disc::file_kind);
            list.push(DiscMap { stem: stem.clone(), kind });
            seen.push((stem, path.as_path()));
        }
        list.sort_by(|a, b| a.stem.cmp(&b.stem));
        Ok(list)
    }

    /// Opens map `file` (`guardian.map`): the loose one of that name, else
    /// the disc's `maps/<file>`.
    pub fn open_map(&self, file: &str) -> h3_map::Result<H3Map<SourceReader>> {
        match self.loose_file(file) {
            Some(path) => {
                let mut stream = DiscRef::Path(path.to_owned()).stream()?;
                let len = stream.seek(SeekFrom::End(0))?;
                stream.seek(SeekFrom::Start(0))?;
                H3Map::open(xiso::FileSlice::new(stream, 0, len))
            }
            None => disc::open_map(self.disc.stream()?, &format!("{}{file}", disc::MAPS_DIR)),
        }
    }

    /// Opens map `stem` and the shared maps its `play` tag names, each by
    /// [`Maps::open_map`].
    pub fn open_set(&self, stem: &str) -> h3_map::Result<MapSet<SourceReader>> {
        disc::open_set_by(|file| self.open_map(file), stem)
    }

    /// The resource index of every map: the disc's and the loose ones.
    pub fn resource_index(&self, report: impl FnMut(String)) -> Result<ResourceIndex<SourceReader>> {
        let mut files: Vec<String> = disc::list_maps(self.stream()?)
            .map_err(|e| anyhow!("{}: listing the maps: {e}", self.disc.label()))?
            .into_iter()
            .map(|(file, _)| file)
            .filter(|file| self.loose_file(file).is_none())
            .collect();
        files.extend(self.loose.iter().map(|p| file_name(p)));
        Ok(disc::resource_index_by(files, |file| self.open_map(file), report))
    }

    /// The whole of map `file`'s bytes (its hash names the source).
    pub fn read_map(&self, file: &str) -> Result<Vec<u8>> {
        match self.loose_file(file) {
            Some(path) => {
                let mut bytes = Vec::new();
                DiscRef::Path(path.to_owned())
                    .stream()
                    .and_then(|mut s| s.read_to_end(&mut bytes))
                    .map_err(|e| anyhow!("reading {}: {e}", path.display()))?;
                Ok(bytes)
            }
            None => disc::read_file(self.stream()?, &format!("{}{file}", disc::MAPS_DIR))
                .map_err(|e| anyhow!("reading {file} from {}: {e}", self.disc.label())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{fixture_disc, h3_header};

    /// A disc of `shared.map` and `guardian.map` in a new folder, and its
    /// `h3x/` holding `loose`.
    fn folder(loose: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, DiscRef, Vec<PathBuf>) {
        let dir = tempfile::tempdir().unwrap();
        let iso = dir.path().join("halo3.iso");
        let files = vec![("shared.map".to_owned(), h3_header(3)), ("guardian.map".to_owned(), h3_header(1))];
        std::fs::write(&iso, fixture_disc(&files)).unwrap();
        let h3x = dir.path().join("h3x");
        std::fs::create_dir(&h3x).unwrap();
        let paths = loose
            .iter()
            .map(|(name, bytes)| {
                std::fs::write(h3x.join(name), bytes).unwrap();
                h3x.join(name)
            })
            .collect();
        (dir, DiscRef::Path(iso), paths)
    }

    #[test]
    fn loose_files_are_found_by_name_in_any_case() {
        let disc = DiscRef::Path("halo3.iso".into());
        let loose = [PathBuf::from("h3x/Armory.MAP"), PathBuf::from("h3x/sandbox.map")];
        let maps = Maps { disc: &disc, loose: &loose };
        assert_eq!(maps.loose_file("armory.map"), Some(Path::new("h3x/Armory.MAP")));
        assert_eq!(maps.loose_file("shared.map"), None);
        assert_eq!(maps.label_of("sandbox.map"), "h3x/sandbox.map");
        assert_eq!(maps.label_of("shared.map"), "halo3.iso");
    }

    #[test]
    fn the_listing_joins_the_loose_maps_to_the_discs_by_stem() {
        let (_dir, disc, loose) = folder(&[("Armory.map", h3_header(1)), ("broken.map", b"head".to_vec())]);
        let kinds = Maps { disc: &disc, loose: &loose }.kinds().unwrap();
        let stems: Vec<_> = kinds.iter().map(|m| m.stem.as_str()).collect();
        assert_eq!(stems, ["armory", "broken", "guardian", "shared"]);
        assert_eq!(kinds[0].kind, Ok(h3_map::MapType::Multiplayer));
        assert!(kinds[1].kind.as_ref().unwrap_err().contains("shorter than the header"), "{:?}", kinds[1]);
        assert_eq!(Maps::disc(&disc).kinds().unwrap().len(), 2);
        // A loose map's bytes are its file's.
        let maps = Maps { disc: &disc, loose: &loose };
        assert_eq!(maps.read_map("armory.map").unwrap(), h3_header(1));
        assert_eq!(maps.read_map("guardian.map").unwrap(), h3_header(1));
    }

    #[test]
    fn a_loose_map_named_like_another_map_is_refused_naming_both() {
        let (_dir, disc, loose) = folder(&[("Guardian.map", h3_header(1))]);
        let e = Maps { disc: &disc, loose: &loose }.kinds().unwrap_err().to_string();
        assert!(e.contains("guardian.map is on the disc") && e.contains("Guardian.map"), "{e}");
        let (dir, disc, mut loose) = folder(&[("armory.map", h3_header(1))]);
        let other = dir.path().join("armory.map");
        std::fs::write(&other, h3_header(1)).unwrap();
        loose.push(other);
        let e = Maps { disc: &disc, loose: &loose }.kinds().unwrap_err().to_string();
        assert!(e.contains("one name cannot be two maps") && e.contains("h3x"), "{e}");
    }
}
