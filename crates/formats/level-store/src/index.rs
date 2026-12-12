//! Read-only imported tag index and per-mode variant selection.
use crate::{Error, LevelEntry, LevelKind, SourceKind, key::Game, parse_group};
use map::FourCC;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tags::repo::TagKey;

/// A finished inputs hash.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct InputsHash(pub [u8; 32]);

impl InputsHash {
    /// Lowercase hex.
    pub fn hex(&self) -> String {
        tags::repo::hex(&self.0)
    }

    /// From lowercase hex.
    pub fn parse(s: &str) -> Option<Self> {
        if s.len() != 64 || !s.is_ascii() {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, b) in out.iter_mut().enumerate() {
            *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
        }
        Some(Self(out))
    }
}

/// One line of the index: a stored file of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexEntry {
    /// The inputs hash the file was converted from.
    pub inputs: InputsHash,
    /// Where the first map to give it came from.
    pub source: SourceKind,
    /// That map's stem.
    pub map: String,
    /// The converter version.
    pub converter: u32,
    /// The variant's name; `None` for the main file.
    pub variant: Option<String>,
}

/// Groups a level conversion builds for itself: the scenario, its BSPs and
/// their lightmaps (`h1_convert::scratch::BUILT_HERE`). A BSP's and a
/// lightmap's key is the base map's path, so every level built on one base
/// (Blood Gulch, Sidewinder and the Halo PC levels on coagulation) puts the
/// same key. Each is that level's own: it is never the disc's by key, and
/// no source order applies; other inputs make a variant the level names.
pub const LEVEL_OWN: [FourCC; 3] = [FourCC(*b"scnr"), FourCC(*b"sbsp"), FourCC(*b"ltmp")];

/// Whether `key` is of a [`LEVEL_OWN`] group.
pub fn level_own(key: &TagKey) -> bool {
    LEVEL_OWN.contains(&key.group)
}

/// All versions of each imported tag.
pub type Index = BTreeMap<TagKey, Vec<IndexEntry>>;

fn read_opt(path: &Path) -> Result<Option<String>, Error> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::Corrupt {
            file: path.display().to_string(),
            why: e.to_string(),
        }),
    }
}

/// Read both halves of the variant index without opening a writable store.
pub fn read(game: Game, root: &Path) -> Result<(Index, BTreeMap<String, LevelEntry>), Error> {
    let dir = root.join(game.dir());
    let mut index = Index::new();
    let mut levels = BTreeMap::new();
    if let Some(text) = read_opt(&dir.join("index"))? {
        for (n, line) in text.lines().enumerate() {
            let bad = |w: &str| Error::Corrupt {
                file: format!("{}/index", game.dir()),
                why: format!("line {}: {w}", n + 1),
            };
            let f: Vec<&str> = line.split('\t').collect();
            let [g, path, inputs, source, map, conv, var] = f[..] else {
                return Err(bad("want 7 fields"));
            };
            let key = TagKey::new(parse_group(g).ok_or_else(|| bad("group"))?, path);
            index.entry(key).or_default().push(IndexEntry {
                inputs: InputsHash::parse(inputs).ok_or_else(|| bad("inputs hash"))?,
                source: SourceKind::parse(source).ok_or_else(|| bad("source"))?,
                map: map.into(),
                converter: conv.parse().map_err(|_| bad("converter"))?,
                variant: (var != "-").then(|| var.to_string()),
            });
        }
    }
    if let Ok(rd) = std::fs::read_dir(dir.join("levels")) {
        let mut names: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        names.sort();
        for p in names {
            if p.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            let file = format!(
                "{}/levels/{}",
                game.dir(),
                p.file_name().unwrap().to_string_lossy()
            );
            let e = LevelEntry::from_toml(
                &file,
                &std::fs::read_to_string(&p).map_err(|e| Error::Corrupt {
                    file: file.clone(),
                    why: e.to_string(),
                })?,
            )?;
            levels.insert(e.stem.clone(), e);
        }
    }

    Ok((index, levels))
}

/// Resolve foreign gameplay tags without choosing a donor scenario.
pub fn exported_copies(
    game: Game,
    root: &Path,
    kind: LevelKind,
) -> Result<BTreeMap<TagKey, String>, Error> {
    let (index, levels) = read(game, root)?;
    Ok(index
        .into_iter()
        .filter_map(|(k, entries)| {
            let copy = disc_copy(&k, kind, &entries, &levels)?;
            Some((k, copy))
        })
        .collect())
}

/// A disc import can write only variants when the repository already has
/// a main file and its index is rebuilt. Each disc line still counts.
/// A level's own scenario, BSPs and lightmaps never transfer by key.
pub fn disc_holds(key: &TagKey, entries: &[IndexEntry]) -> bool {
    !level_own(key) && entries.iter().any(|e| e.source == SourceKind::Disc)
}

/// Select the variant preferred by disc levels of this kind.
/// A missing variant selects the primary tag.
pub fn disc_copy(
    key: &TagKey,
    kind: LevelKind,
    entries: &[IndexEntry],
    levels: &BTreeMap<String, LevelEntry>,
) -> Option<String> {
    if !disc_holds(key, entries) {
        return None;
    }
    if let Some(read) = disc_read(entries, levels, key, Some(kind))
        .or_else(|| disc_read(entries, levels, key, None))
    {
        return read;
    }
    // The latest converter's: the index keeps a line per converter
    // version a key was put under, and older lines name stale files.
    entries
        .iter()
        .filter(|e| e.source == SourceKind::Disc)
        .max_by_key(|e| e.converter)
        .and_then(|e| e.variant.clone())
}

/// The copy of `key` most disc levels (of `kind`, or of any kind for
/// `None`) read: per disc level entry, the variant it names, else the
/// main file (`None`) when the level put or met the key (an index line
/// of its map). A level that reused a copy another map put has no
/// line of its own, so its entry, not the index, says what it reads.
/// A tie goes to the main file, then to the lowest variant name. The
/// outer `None` when no such level reaches the key.
fn disc_read(
    entries: &[IndexEntry],
    levels: &BTreeMap<String, LevelEntry>,
    key: &TagKey,
    kind: Option<LevelKind>,
) -> Option<Option<String>> {
    let mut read: BTreeMap<Option<&str>, usize> = BTreeMap::new();
    for level in levels
        .values()
        .filter(|l| l.source == SourceKind::Disc && kind.is_none_or(|k| l.kind == k))
    {
        let met = entries
            .iter()
            .any(|e| e.source == SourceKind::Disc && e.map == level.stem);
        let copy = match level.variants.get(key) {
            Some(v) => Some(v.as_str()),
            None if met => None,
            None => continue,
        };
        *read.entry(copy).or_default() += 1;
    }
    let mut best: Option<(Option<&str>, usize)> = None;
    for (copy, n) in read {
        if best.is_none_or(|(_, most)| n > most) {
            best = Some((copy, n));
        }
    }
    best.map(|(copy, _)| copy.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn exported_copies_follow_mode_and_keep_scenarios_local() {
        let dir = tempfile::tempdir().unwrap();
        let game = Game::Halo3;
        let root = dir.path();
        let folder = root.join(game.dir());
        assert!(
            exported_copies(game, root, LevelKind::Campaign)
                .unwrap()
                .is_empty()
        );
        fs::create_dir_all(folder.join("levels")).unwrap();
        let hash = "00".repeat(32);
        let mut index = String::new();
        for (stem, kind, copy) in [("yard", "multiplayer", "-"), ("forest", "campaign", "solo")] {
            for group in ["mode", "scnr"] {
                index.push_str(&format!(
                    "{group}\thalo3\\model\t{hash}\tdisc\t{stem}\t1\t{copy}\n"
                ));
            }
            let mut entry = format!(
                r#"stem = "{stem}"
kind = "{kind}"
source = "disc"
sandbox = "halo3"
scenario = 'scnr:halo3\{stem}'
"#
            );
            if copy != "-" {
                entry.push_str(
                    "[variants]\n'mode:halo3\\model' = 'solo'\n'scnr:halo3\\model' = 'solo'\n",
                );
            }
            fs::write(folder.join(format!("levels/{stem}.toml")), entry).unwrap();
        }
        fs::write(folder.join("index"), &index).unwrap();
        assert!(
            exported_copies(game, root, LevelKind::Multiplayer)
                .unwrap()
                .is_empty()
        );
        let key = TagKey::new(FourCC(*b"mode"), r"halo3\model");
        assert_eq!(
            exported_copies(game, root, LevelKind::Campaign).unwrap(),
            BTreeMap::from([(key, "solo".into())])
        );
        fs::write(folder.join("index"), format!("{index}truncated")).unwrap();
        assert!(exported_copies(game, root, LevelKind::Campaign).is_err());
    }
}
