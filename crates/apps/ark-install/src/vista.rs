//! The `halo2-vista` converter of `convert` items (docs/formats/map/vista-import.md,
//! "In the product"): each Halo 2 Vista campaign or multiplayer map of the
//! folder the scan found becomes a level of the tag store, built over the
//! Xbox store with `vista_mcc_tags::import::to_xbox_map_over_store` and kept with
//! `workspace::converted::store_converted`, as the Map Pack's maps are.
//!
//! - **Input:** the folder of Vista maps (`Kind::Halo2Vista`). Its identity
//!   is the Vista shared caches' names, sizes and header checksums; each
//!   map's own name, size and header checksum is its unit's key.
//! - **Units:** one per campaign or multiplayer map whose stem the store
//!   does not hold already. A stem the Xbox disc's extract (or another
//!   converter) holds is skipped with a line: that map is used.
//! - **Output:** the level's marker, `<store>/maps/<stem>.converted`.
//!
//! A map that does not convert (a tag the import refuses, a pointer into a
//! cache the store cannot give) fails its unit with that error; nothing
//! falls back.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use map::{CacheType, ResourceFile};
use vista_mcc_map::{VistaMccHeader, VistaMccKind, VistaMccMap, VISTA};
use vista_mcc_tags::import::{ImportReport, to_xbox_map_over_store};
use vista_mcc_tags::import_shaders::How;
use workspace::converted::{marked, marker_path, verified};
use workspace::{ConvertSpec, Converter, Input, Unit};

/// The recipe's `converter`.
pub const CONVERTER: &str = "halo2-vista";

/// Changes whenever the same maps would convert to other output.
const VERSION: &str = "1";

/// The Vista shared caches a map's raw pointers name, by file stem.
const CACHES: [(&str, ResourceFile); 3] = [
    ("mainmenu", ResourceFile::MainMenu),
    ("shared", ResourceFile::Shared),
    ("single_player_shared", ResourceFile::SinglePlayerShared),
];

/// The Vista maps in `folder`, converted into the store under `data`.
pub struct Vista {
    /// The Halo 2 Xbox disc: the Xbox shared caches the stored level reads.
    pub game_disc: PathBuf,
    pub data: PathBuf,
    /// The folder of Vista maps the scan found; `None`: there is no input.
    pub folder: Option<PathBuf>,
    /// The lines [`Converter::units`] has for the person (the maps the
    /// store already holds), said when the conversion runs.
    skipped: RefCell<Vec<String>>,
}

impl Vista {
    pub fn new(game_disc: PathBuf, data: PathBuf, folder: Option<PathBuf>) -> Self {
        Self { game_disc, data, folder, skipped: RefCell::new(Vec::new()) }
    }

    fn store(&self) -> PathBuf {
        content::store::tags_root(&self.data)
    }
}

/// One Vista map file: its stem, path and header facts.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MapFile {
    stem: String,
    path: PathBuf,
    size: u64,
    checksum: u32,
    cache_type: CacheType,
}

impl MapFile {
    /// What a unit's key or the input's identity holds for it.
    fn identity(&self) -> String {
        format!("{} {} {:08x}", self.stem, self.size, self.checksum)
    }
}

/// The Vista map at `path`, read from its header alone; `None`: not one.
fn read_head(path: &Path) -> Option<MapFile> {
    let stem = path.file_stem()?.to_str()?.to_ascii_lowercase();
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut head = vec![0u8; VISTA.size];
    f.read_exact(&mut head).ok()?;
    let h = VistaMccHeader::read(&head).ok()?;
    (h.kind == VistaMccKind::Vista).then_some(MapFile {
        stem,
        path: path.to_owned(),
        size,
        checksum: h.checksum,
        cache_type: h.cache_type,
    })
}

/// Every Vista map directly in `folder`, by stem.
fn maps_in(folder: &Path) -> Vec<MapFile> {
    let mut out: Vec<MapFile> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("map")))
        .filter_map(|p| read_head(&p))
        .collect();
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    out.dedup_by(|a, b| a.stem == b.stem);
    out
}

fn is_cache(stem: &str) -> bool {
    CACHES.iter().any(|(name, _)| *name == stem)
}

/// The Xbox shared caches, read from the Halo 2 disc as the Map Pack's are.
struct XboxCaches<'a>(&'a Path);

impl workspace::BaseMaps for XboxCaches<'_> {
    fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        cmd_h1::h1_cmd::read_h2_map(self.0, name).map_err(|e| format!("{e:#}"))
    }
}

/// How a shader was refitted, without its counts.
fn how_name(how: &How) -> &'static str {
    match how {
        How::Copied => "copied",
        How::Recoloured => "recoloured",
        How::Reslotted { .. } => "reslotted",
        How::Approximated { .. } => "approximated",
    }
}

fn counts(by: &BTreeMap<String, usize>) -> String {
    by.iter().map(|(k, n)| format!("{k} {n}")).collect::<Vec<_>>().join(", ")
}

/// The line a converted map's report gives.
fn report_line(stem: &str, r: &ImportReport) -> String {
    let mut line = format!(
        "halo2 vista: {stem}: {} converted, {} from the store, {} sounds",
        r.converted,
        r.from_base.len(),
        r.sounds + r.store_sounds
    );
    if !r.vista_shaders.is_empty() {
        let mut how: BTreeMap<String, usize> = BTreeMap::new();
        for (_, h) in &r.vista_shaders {
            *how.entry(how_name(h).to_owned()).or_insert(0) += 1;
        }
        line += &format!(", shaders {}", counts(&how));
    }
    if !r.absent.is_empty() {
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for (k, _) in &r.absent {
            *by.entry(k.group.to_string()).or_insert(0) += 1;
        }
        line += &format!(", absent {} ({})", r.absent.len(), counts(&by));
    }
    line
}

impl Vista {
    /// Convert one map into the store.
    fn convert_one(
        &self,
        file: &MapFile,
        caches: &[(ResourceFile, &VistaMccMap)],
        say: &mut dyn FnMut(String),
    ) -> Result<(), String> {
        let map = VistaMccMap::open(&file.path).map_err(|e| format!("{}: {e}", file.path.display()))?;
        if map.kind() != VistaMccKind::Vista {
            return Err(format!("{} is a {} map", file.path.display(), map.kind().label()));
        }
        let store = self.store();
        let (bytes, report) =
            to_xbox_map_over_store(&map, caches, &store).map_err(|e| e.to_string())?;
        drop(map);
        workspace::converted::store_converted(
            &store,
            &file.stem,
            &bytes,
            &XboxCaches(&self.game_disc),
            CONVERTER,
        )?;
        say(report_line(&file.stem, &report));
        Ok(())
    }
}

impl Converter for Vista {
    fn name(&self) -> &str {
        CONVERTER
    }

    fn version(&self) -> String {
        VERSION.to_owned()
    }

    fn input(&self, _: &ConvertSpec) -> Result<Input, String> {
        let folder = self
            .folder
            .clone()
            .ok_or_else(|| "no folder of Halo 2 Vista maps (h2 import finds one beside the disc)".to_owned())?;
        let maps = maps_in(&folder);
        if !maps.iter().any(|m| !is_cache(&m.stem)) {
            return Err(format!("no Halo 2 Vista maps in {}", folder.display()));
        }
        let identity = maps
            .iter()
            .filter(|m| is_cache(&m.stem))
            .map(MapFile::identity)
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Input { label: folder.display().to_string(), identity, path: folder })
    }

    /// Levels this converter stored before the stamps did.
    fn kept(&self, _: &ConvertSpec) -> bool {
        let root = self.store();
        workspace::converted::levels(&root)
            .iter()
            .any(|mark| verified(&root, mark, CONVERTER).is_some())
    }

    fn units(&self, input: &Input, spec: &ConvertSpec) -> Result<Vec<Unit>, String> {
        if let Some(k) = spec.settings.keys().next() {
            return Err(format!("settings: the halo2-vista converter takes none, not {k:?}"));
        }
        let root = self.store();
        let mut skipped = Vec::new();
        let mut units = Vec::new();
        for m in maps_in(&input.path) {
            if is_cache(&m.stem)
                || !matches!(m.cache_type, CacheType::Campaign | CacheType::Multiplayer)
            {
                continue;
            }
            match marked(&root, &m.stem) {
                Some(mark) if mark.converter != CONVERTER => {
                    skipped.push(format!(
                        "halo2 vista: {}: skipped, the store holds it from {}; that map is used",
                        m.stem, mark.converter
                    ));
                    continue;
                }
                None if tags::repo::StoreFile::exists(&root, &m.stem) => {
                    skipped.push(format!(
                        "halo2 vista: {}: skipped, the Xbox disc has it; the Xbox map is used",
                        m.stem
                    ));
                    continue;
                }
                _ => {}
            }
            units.push(Unit {
                output: Some(marker_path(&root, &m.stem)),
                key: m.identity(),
                name: m.stem,
            });
        }
        *self.skipped.borrow_mut() = skipped;
        Ok(units)
    }

    fn convert(
        &self,
        input: &Input,
        _: &ConvertSpec,
        todo: &[Unit],
        say: &mut dyn FnMut(String),
        done: &mut dyn FnMut(&str, Result<(), String>),
    ) {
        for line in self.skipped.borrow_mut().drain(..) {
            say(line);
        }
        if todo.is_empty() {
            return;
        }
        let maps = maps_in(&input.path);
        // The Vista shared caches the maps' raw pointers name, opened once.
        let mut opened: Vec<(ResourceFile, VistaMccMap)> = Vec::new();
        for (name, which) in CACHES {
            let Some(m) = maps.iter().find(|m| m.stem == name) else {
                continue;
            };
            match VistaMccMap::open(&m.path) {
                Ok(cache) => opened.push((which, cache)),
                Err(e) => {
                    let why = format!("{}: {e}", m.path.display());
                    for unit in todo {
                        done(&unit.name, Err(why.clone()));
                    }
                    return;
                }
            }
        }
        let caches: Vec<(ResourceFile, &VistaMccMap)> = opened.iter().map(|(f, m)| (*f, m)).collect();
        for unit in todo {
            let r = match maps.iter().find(|m| m.stem == unit.name) {
                Some(file) if file.identity() == unit.key => self.convert_one(file, &caches, say),
                Some(_) => Err(format!("{} changed while converting", unit.name)),
                None => Err(format!("{} is gone from {}", unit.name, input.path.display())),
            };
            done(&unit.name, r);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::FourCC;
    use tags::repo::TagKey;

    #[test]
    fn the_line_counts_shaders_by_kind_and_absent_tags_by_group() {
        let key = |g: &[u8; 4], p: &str| TagKey::new(FourCC(*g), p);
        let r = ImportReport {
            converted: 5,
            from_base: vec![key(b"stem", "invented\\template")],
            dropped: Vec::new(),
            vista_shaders: vec![
                (key(b"shad", "invented\\a"), How::Copied),
                (key(b"shad", "invented\\b"), How::Reslotted { dropped_animations: 2 }),
                (key(b"shad", "invented\\c"), How::Copied),
            ],
            refused: Vec::new(),
            absent: vec![
                (key(b"scen", "invented\\rock"), key(b"scnr", "invented\\level")),
                (key(b"bitm", "invented\\decal"), key(b"scnr", "invented\\level")),
                (key(b"scen", "invented\\tree"), key(b"scnr", "invented\\level")),
            ],
            sounds: 2,
            store_sounds: 0,
            lightmap_pages_p8: 0,
            lightmap_pages: Vec::new(),
        };
        assert_eq!(
            report_line("invented", &r),
            "halo2 vista: invented: 5 converted, 1 from the store, 2 sounds, \
             shaders copied 2, reslotted 1, absent 3 (bitm 1, scen 2)"
        );
    }

    #[test]
    fn no_folder_or_no_maps_is_no_input() {
        let t = tempfile::tempdir().unwrap();
        let spec = ConvertSpec::parse(b"converter = 'halo2-vista'").unwrap();
        let none = Vista::new("halo2.iso".into(), t.path().into(), None);
        assert!(none.input(&spec).unwrap_err().contains("no folder"));
        std::fs::write(t.path().join("text.map"), b"not a map").unwrap();
        let empty = Vista::new("halo2.iso".into(), t.path().into(), Some(t.path().into()));
        assert!(empty.input(&spec).unwrap_err().contains("no Halo 2 Vista maps"));
        assert!(!empty.kept(&spec));
    }
}
