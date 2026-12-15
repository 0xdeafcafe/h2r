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

/// Groups a level conversion builds for itself: the scenario, its BSPs,
/// their lightmaps and their wide geometry (`h1_convert::scratch::BUILT_HERE`). A BSP's and a
/// lightmap's key is the base map's path, so every level built on one base
/// (Blood Gulch, Sidewinder and the Halo PC levels on coagulation) puts the
/// same key. Each is that level's own: it is never the disc's by key, and
/// no source order applies; other inputs make a variant the level names.
pub const LEVEL_OWN: [FourCC; 4] = [FourCC(*b"scnr"), FourCC(*b"sbsp"), FourCC(*b"ltmp"), FourCC(*b"wgeo")];

/// Whether `key` is of a [`LEVEL_OWN`] group.
pub fn level_own(key: &TagKey) -> bool {
    LEVEL_OWN.contains(&key.group)
}

/// All versions of each imported tag.
pub type Index = BTreeMap<TagKey, Vec<IndexEntry>>;

fn read_opt(path: &Path) -> Result<Option<String>, Error> {
    match hostfs::read_to_string(path) {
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
    if let Ok(rd) = hostfs::read_dir(dir.join("levels")) {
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
                &hostfs::read_to_string(&p).map_err(|e| Error::Corrupt {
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
    sandbox_copies(game, root, kind, None)
}

/// Resolve tags a sandbox can add, including objects absent from a level
/// of its own game. An implicit primary file is authoritative locally if
/// it is still current. The caller keeps explicit level choices first.
pub fn sandbox_copies(
    game: Game,
    root: &Path,
    kind: LevelKind,
    level_game: Option<Game>,
) -> Result<BTreeMap<TagKey, String>, Error> {
    let (index, levels) = read(game, root)?;
    Ok(index
        .into_iter()
        .filter_map(|(k, entries)| {
            let copy = select_copy(&k, kind, &entries, &levels, true)?;
            if level_game == Some(game)
                && generation(&entries, None) >= generation(&entries, Some(&copy))
            {
                return None;
            }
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

/// The same content may have been exported again by a newer converter.
/// Reuse creates no per-level index line, so match the copy, not the stem.
fn generation(entries: &[IndexEntry], copy: Option<&str>) -> Option<u32> {
    entries
        .iter()
        .filter(|e| e.source == SourceKind::Disc && e.variant.as_deref() == copy)
        .map(|e| e.converter)
        .max()
}

/// Select the variant preferred by disc levels of this kind.
/// A missing variant selects the primary tag.
pub fn disc_copy(
    key: &TagKey,
    kind: LevelKind,
    entries: &[IndexEntry],
    levels: &BTreeMap<String, LevelEntry>,
) -> Option<String> {
    select_copy(key, kind, entries, levels, false)
}

fn select_copy(
    key: &TagKey,
    kind: LevelKind,
    entries: &[IndexEntry],
    levels: &BTreeMap<String, LevelEntry>,
    prefer_current: bool,
) -> Option<String> {
    if !disc_holds(key, entries) {
        return None;
    }
    if let Some(read) = disc_read(entries, levels, key, Some(kind), prefer_current)
        .or_else(|| disc_read(entries, levels, key, None, prefer_current))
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
    prefer_current: bool,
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
    // A partial re-export leaves old level entries in place. Only copies
    // actually selected in this mode compete. Among those, the sandbox
    // uses the newest converter for this key, then the original vote order.
    // Halo PC import keeps its disc source precedence unchanged.
    let mut best = None;
    let mut rank = None;
    for (copy, n) in read {
        let version = if prefer_current { generation(entries, copy) } else { None };
        let candidate = (version, n);
        if rank.is_none_or(|current| candidate > current) {
            best = Some(copy);
            rank = Some(candidate);
        }
    }
    best.map(|copy| copy.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn sandbox_ranks_current_copies_within_each_mode_before_counting_votes() {
        use LevelKind::{Campaign, Multiplayer};
        let key = TagKey::new(FourCC(*b"nhdt"), r"halo3\ui\hud");
        let entry = |map: &str, converter, copy: Option<&str>| IndexEntry {
            inputs: InputsHash([0; 32]),
            source: SourceKind::Disc,
            map: map.into(),
            converter,
            variant: copy.map(str::to_owned),
        };
        let mut entries = vec![
            entry("base", 9, None),
            entry("old", 146, Some("old-hud")),
            entry("arena", 150, Some("new-hud")),
            entry("mission", 151, Some("solo")),
            entry("unused", 152, Some("unused")),
        ];
        let mut levels = BTreeMap::new();
        for (stem, kind, copy) in [
            ("old", Multiplayer, "old-hud"),
            ("reused", Multiplayer, "old-hud"),
            ("arena", Multiplayer, "new-hud"),
            ("mission", Campaign, "solo"),
        ] {
            levels.insert(stem.to_owned(), LevelEntry {
                stem: stem.into(),
                kind,
                source: SourceKind::Disc,
                sandbox: "halo3".into(),
                scenario: TagKey::new(FourCC(*b"scnr"), format!("halo3\\levels\\{stem}")),
                variants: BTreeMap::from([(key.clone(), copy.into())]),
                info: Default::default(),
            });
        }
        assert_eq!(select_copy(&key, Multiplayer, &entries, &levels, true).as_deref(), Some("new-hud"));
        assert_eq!(select_copy(&key, Campaign, &entries, &levels, true).as_deref(), Some("solo"));
        assert_eq!(disc_copy(&key, Multiplayer, &entries, &levels).as_deref(), Some("old-hud"));
        // Identical content under a current converter participates normally.
        entries.push(entry("old", 150, Some("old-hud")));
        assert_eq!(select_copy(&key, Multiplayer, &entries, &levels, true).as_deref(), Some("old-hud"));
    }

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
