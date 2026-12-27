//! A tag taken from another map (`take: '<map>'` in a `tag` item's file,
//! docs/tools/workspace/tag-workspace.md, "New from this and Bring into"),
//! on a build over the map itself: the tag and what it names that the map
//! lacks are read from the tag tree ([`crate::assets::OfMap`]) and laid in
//! as new tags (`tag_repo_build::build::add_closure`), the map's own used
//! where it holds one.
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use content::disc_mark;
use map::build::{TagPayload, TagSet};
use tag_repo_build::build::{SoundAnswer, add_closure};
use tags::repo::{TagKey, TagRepo, TagSource};

use crate::edits::{key_text, parse_key};
pub use crate::sandbox_source::refit::halo2_physics;
use crate::sandbox_source::refit::Refit;
use crate::take_sounds::{Home, Homes, SND, TakeSounds};
use crate::{donor, reach};

/// What the takes of one build brought from converted levels: each tag and
/// the copy that was read, `None` for the main file. Two takes may name one
/// tag; the second must read the copy the first brought.
pub type Brought = BTreeMap<TagKey, Option<String>>;

/// What one take added.
#[derive(Debug, Default)]
pub struct Added {
    /// The tags, the asked one first.
    pub keys: Vec<TagKey>,
    /// Of them, the sounds, whose rows are in the map's sound gestalt.
    pub sounds: usize,
}

/// Why a take added nothing.
#[derive(Debug)]
pub enum Why {
    /// It cannot be read here or cannot be laid in this map. The set is as
    /// it was.
    Refused(String),
    /// The set is part written, and the build stops.
    Broke(String),
}

/// The tags of the map `map` of `tree`, one of the game's own.
pub(crate) fn another(tree: &Path, map: &str) -> Result<Box<dyn TagSource>, String> {
    let repo = TagRepo::open(tree).map_err(|e| format!("this machine has no tag tree ({e})"))?;
    if !repo.has_manifest(map) {
        return Err(format!("the tag tree has no map {map}"));
    }
    Ok(Box::new(TagRepo::for_map(tree, map).map_err(|e| format!("{map}: {e}"))?))
}

/// Add `key` to `set`, the map `map`, as the map `from` of `tree` holds it;
/// a vehicle on the physics of the Halo 2 vehicle `drive`, when one is named.
pub(crate) fn add(
    tree: &Path,
    set: &mut TagSet,
    key: &TagKey,
    from: &str,
    drive: Option<&TagKey>,
    map: &str,
    brought: &mut Brought,
) -> Result<Added, Why> {
    let what = |why: String| Why::Refused(format!("taking {} from {from}: {why}", key_text(key)));
    let held: BTreeSet<TagKey> = set
        .slots
        .iter()
        .filter_map(|s| Some(TagKey::new(s.tag.as_ref()?.group, s.name.as_deref()?)))
        .collect();
    let repo = TagRepo::open(tree).map_err(|e| what(format!("this machine has no tag tree ({e})")))?;
    let mut copies = Brought::new();
    let halo2 = repo.has_manifest(from);
    let mut src: Box<dyn TagSource> = if halo2 {
        if let Some(drive) = drive {
            return Err(what(format!("{from} is a Halo 2 map, whose vehicles run Halo 2's physics: `drive` {} says nothing", key_text(drive))));
        }
        Box::new(TagRepo::for_map(tree, from).map_err(|e| what(e.to_string()))?)
    } else {
        // A converted level's: at the copies that level reads.
        let held: Brought = held.iter().map(|k| (k.clone(), brought.get(k).cloned().flatten())).collect();
        match donor::take_layer(tree, from, key, map, &held).map_err(Why::Refused)? {
            Some((layer, _)) => {
                copies.extend(layer.copies().map(|(k, copy)| (k.clone(), copy.map(str::to_owned))));
                match drive {
                    Some(drive) => Box::new(Refit::of(tree, layer, key, drive).map_err(what)?),
                    None => Box::new(layer),
                }
            }
            None => return Err(what("the tag tree has no such map".into())),
        }
    };
    let closure = reach::reach(src.as_mut(), std::slice::from_ref(key), &held).map_err(what)?;
    if !closure.ok() {
        return Err(what(closure.blockers.join("; ")));
    }
    let heard = closure
        .added()
        .filter_map(|t| parse_key(&t.tag).ok())
        .filter(|k| k.group == SND && !donor::is_converted_key(k))
        .map(|k| (copies.get(&k).cloned().flatten(), k));
    let homes = homes(tree, from, halo2, heard.collect()).map_err(what)?;
    let broke = |why: String| Why::Broke(format!("taking {} from {from}: {why}", key_text(key)));
    let mut sounds = TakeSounds::new(tree, homes);
    let added = add_closure(set, src.as_mut(), std::slice::from_ref(key), Some(&mut sounds)).map_err(|e| broke(e.to_string()))?;
    let placed = sounds.placed;
    sounds.finish(set).map_err(broke)?;
    if !halo2 {
        mark(set);
    }
    brought.extend(copies);
    Ok(Added { keys: added.keys, sounds: placed })
}

/// Say in `set` that it is built from the player's own disc
/// (docs/apps/studio/structure-pack.md, "Built from your disc"): it holds
/// what was converted from one, or lines of its scripts.
pub(crate) fn mark(set: &mut TagSet) {
    if !set.raw.iter().any(|r| r.bytes == disc_mark::MARK) {
        set.add_raw(disc_mark::MARK.to_vec(), 16);
    }
}

/// Place the sounds `takes` (each tag and the map it is from) brought into
/// `set`, a map built from the stack `src` over a base that holds `held`:
/// its closure laid each `snd!` with the indices it is stored with. A set
/// that holds what a converted level gave is marked ([`mark`]).
pub(crate) fn settle_sounds(
    tree: &Path,
    set: &mut TagSet,
    src: &mut dyn TagSource,
    takes: &[(TagKey, String)],
    held: &BTreeSet<TagKey>,
) -> Result<(), String> {
    let repo = TagRepo::open(tree).map_err(|e| e.to_string())?;
    let mut seen: BTreeSet<TagKey> = BTreeSet::new();
    let mut tags = Vec::new();
    let mut from_maps = BTreeMap::new();
    for (root, from) in takes {
        let donor = donor::find(tree, from)?;
        if donor.is_some() && !held.contains(root) {
            mark(set);
        }
        let mut halo2 = Vec::new();
        let mut todo = vec![root.clone()];
        while let Some(key) = todo.pop() {
            if held.contains(&key) || !seen.insert(key.clone()) {
                continue;
            }
            let Some(tag) = src.read(&key).map_err(|e| format!("reading {}: {e}", key_text(&key)))? else {
                continue;
            };
            todo.extend(tag.references());
            if key.group == SND {
                if !donor::is_converted_key(&key) {
                    halo2.push((donor.as_ref().and_then(|d| d.copy(&key)).map(str::to_owned), key));
                }
                tags.push(tag);
            }
        }
        from_maps.extend(homes(tree, from, repo.has_manifest(from), halo2).map_err(|e| format!("taking {} from {from}: {e}", key_text(root)))?);
    }
    let mut sounds = TakeSounds::new(tree, from_maps);
    for tag in tags {
        // Edited away from everything that named it.
        let Some(id) = set.find(tag.key.group, &tag.key.path) else { continue };
        let header = sounds.place(set, src, &tag).map_err(|e| e.to_string())?;
        match set.tag_mut(id).map(|t| &mut t.payload) {
            Some(TagPayload::Built(block)) if block.bytes.len() >= header.len() => block.bytes[..header.len()].copy_from_slice(&header),
            _ => return Err(format!("{}: not laid as a sound", key_text(&tag.key))),
        }
    }
    sounds.finish(set)
}

/// The map each Halo 2 sound of `sounds` (the copy that is read, and its
/// key) is placed from: the map taken from when it is Halo 2's, else one
/// that has the copy the converted level reads. One with none is the error.
fn homes(tree: &Path, from: &str, halo2: bool, sounds: Vec<(Option<String>, TagKey)>) -> Result<BTreeMap<TagKey, Home>, String> {
    if sounds.is_empty() {
        return Ok(BTreeMap::new());
    }
    let homes = if halo2 { Homes::of_map(tree, from)? } else { Homes::read(tree)? };
    let mut out = BTreeMap::new();
    for (copy, key) in sounds {
        let home = match halo2 {
            true => homes.any(&key),
            false => homes.of(&key, copy.as_deref()),
        };
        let home = home.cloned().ok_or_else(|| format!("{}: no map with a sound gestalt has it", key_text(&key)))?;
        out.insert(key, home);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use map::Map;
    use tags::defs::{Defs, default_record, encode};
    use tags::repo::store::Manifest;
    use tags::repo::{Body, LooseTag, Node, Region, Tree, Value};

    use crate::assets::OfMap;
    use crate::tests::{base, cc, pkg, target};
    use crate::{Loaded, build_map_settled, build_map_streamed};

    use super::*;

    const HIT: &str = "invented\\taken\\hit";
    const PART: &str = "invented\\taken\\part";
    const LOUD: &str = "invented\\taken\\loud";
    const FILE: &str = "taken.effe.yaml";

    fn plain(key: TagKey, refs: &[TagKey]) -> LooseTag {
        let n = refs.len().max(1) as u32 * 4;
        let fields = refs.iter().enumerate().map(|(i, k)| (i as u32 * 4, Value::Ref(k.clone()))).collect();
        let node = Node { bytes: vec![0; n as usize], count: 1, size: n, align: 4, fields };
        LooseTag { key, body: Body::Tree(Tree { nodes: vec![node], ..Tree::default() }) }
    }

    /// A tree whose map `other` holds HIT, which names PART and the
    /// invented map's own `a`, and LOUD, which names a sound.
    fn tree(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("workspace-take-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let jpt = |path: &str| TagKey::new(cc(b"jpt!"), path);
        let eff = |path: &str| TagKey::new(cc(b"effe"), path);
        let snd = TagKey::new(cc(b"snd!"), "invented\\taken\\bang");
        let def = Defs::builtin().group(cc(b"jpt!")).unwrap();
        let part = encode(def, jpt(PART), &default_record(def), Region::Metadata).unwrap();
        let tags = [
            plain(eff(HIT), &[jpt(PART), jpt(crate::tests::A)]),
            part,
            plain(eff(LOUD), std::slice::from_ref(&snd)),
            plain(snd, &[]),
        ];
        let mut repo = TagRepo::create(&root).unwrap();
        for t in &tags {
            repo.put(t).unwrap();
        }
        let manifest = Manifest {
            map: "other".into(),
            name: "other".into(),
            tags: tags.iter().map(|t| (t.key.clone(), None)).collect(),
            ..Default::default()
        };
        repo.put_manifest(&manifest, b"header").unwrap();
        root
    }

    fn takes(id: &str, path: &str, from: &str) -> Loaded {
        let text = format!("take: '{from}'\n");
        pkg(id, &[], &[("tag", FILE, Some(path), "[\"tiny\"]")], &[(FILE, text.as_bytes())])
    }

    fn names(bytes: &[u8]) -> Vec<String> {
        let map = Map::from_reader(std::io::Cursor::new(bytes.to_vec())).unwrap();
        map.tags().iter().filter_map(|t| t.name.clone()).filter(|n| n.contains("taken")).collect()
    }

    /// Two packages take one tag: it and what it names go in once, and the
    /// tag it shares with the map is the map's.
    #[test]
    fn a_take_brings_the_tag_and_what_it_names_into_the_map() {
        let root = tree("adds");
        let bytes = base().build().unwrap().0;
        let packages = [takes("one", HIT, "other"), takes("two", HIT, "other")];
        let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
        let built = build_map_settled(&bytes, &packages, &target(), &BTreeSet::new(), Some(&mut assets)).unwrap();
        assert!(built.report.refused.is_empty(), "{:?}", built.report.refused);
        assert_eq!(names(&built.bytes), [HIT, PART]);
        assert_eq!(built.report.added.len(), 2, "{:?}", built.report.added);

        let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
        let streamed = build_map_streamed((&bytes).into(), &packages, &target(), Some(&BTreeSet::new()), Some(&mut assets));
        assert!(streamed.unwrap().report.refused.is_empty(), "the game's own path takes it too");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `at` past the header of a stored sound, where another sound is named.
    const PAST: u32 = tag_writers::sounds::convert::snd::LEN as u32;

    /// A `snd!` with nothing but a header, and what it names past it.
    fn sound(key: TagKey, names: &[TagKey]) -> LooseTag {
        let mut bytes = vec![0; (PAST + 4 * names.len() as u32) as usize];
        bytes[tag_writers::sounds::convert::snd::PITCH_RANGE_COUNT] = 1;
        let size = bytes.len() as u32;
        let fields = names.iter().enumerate().map(|(i, k)| (PAST + 4 * i as u32, Value::Ref(k.clone()))).collect();
        LooseTag { key, body: Body::Tree(Tree { nodes: vec![Node { bytes, count: 1, size, align: 4, fields }], ..Tree::default() }) }
    }

    /// The payload a converted sound of one invented sample is stored with.
    fn payload(fill: u8) -> Vec<u8> {
        use tag_writers::sounds::convert::{ConvertedSound, PermutationOut, RangeOut, snd};
        let mut header = [0; snd::LEN];
        header[snd::PITCH_RANGE_COUNT] = 1;
        let permutation = PermutationOut { name: "one".into(), skip_fraction: 0, gain: 0, time_ms: 10, mouth: Vec::new(), chunks: vec![vec![fill; 36]] };
        ConvertedSound {
            header,
            playback: [fill; 0x38],
            scale: [0; 0x14],
            ranges: vec![RangeOut { name: "range".into(), parameters: [0; 10], permutations: vec![permutation] }],
            promotion: None,
        }
        .to_payload()
    }

    /// A tree with a converted level `halo1_glade`, whose cart and buggy
    /// name one horn (at the level's own copy) that names a skid, and the
    /// map `other`, whose drum has its rows in that map's gestalt.
    fn heard(name: &str) -> PathBuf {
        use tag_writers::sounds::gestalt::blocks;
        let root = tree(name);
        let effe = |path: &str| TagKey::new(cc(b"effe"), path);
        let snd = |path: &str| TagKey::new(cc(b"snd!"), path);
        let mut repo = TagRepo::open(&root).unwrap();
        let mut stored = |mut tag: LooseTag, fill: u8| {
            let bytes = payload(fill);
            let hash = tags::repo::sha256(&bytes);
            repo.put_raw(&bytes).unwrap();
            if let Body::Tree(t) = &mut tag.body {
                t.raws.push(tags::repo::RawRes { origin: tags::repo::Origin::Local, len: bytes.len() as u32, hash });
            }
            tag
        };
        let skid = stored(sound(snd("halo1\\skid"), &[]), 3);
        let horn = stored(sound(snd("halo1\\horn"), &[snd("halo1\\skid")]), 5);
        // The main file is another level's, which carries no samples.
        repo.put(&sound(snd("halo1\\horn"), &[])).unwrap();
        repo.put(&skid).unwrap();
        repo.put(&plain(effe("halo1\\cart"), &[snd("halo1\\horn")])).unwrap();
        repo.put(&plain(effe("halo1\\buggy"), &[snd("halo1\\horn"), snd("invented\\taken\\drum")])).unwrap();
        let path = repo.path_of(&horn.key, Some("glade"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, tags::repo::format::encode(&horn)).unwrap();

        let mut head = vec![0; 0x58];
        let mut fields = Vec::new();
        let mut nodes = Vec::new();
        for (block, stride, fields_of) in [
            (blocks::PLAYBACKS, 0x38, Vec::new()),
            (blocks::SCALES, 0x14, Vec::new()),
            (blocks::IMPORT_NAMES, 4, vec![(0, Value::String("boom".into()))]),
            (blocks::PITCH_RANGE_PARAMETERS, 10, Vec::new()),
            (blocks::PITCH_RANGES, 12, Vec::new()),
            (blocks::PERMUTATIONS, 16, Vec::new()),
            (blocks::CHUNKS, 12, vec![(0, Value::Raw(0))]),
        ] {
            head[block * 8..][..4].copy_from_slice(&1u32.to_le_bytes());
            nodes.push(Node { bytes: vec![0; stride], count: 1, size: stride as u32, align: 4, fields: fields_of });
            fields.push(((block * 8) as u32, Value::Block(nodes.len() as u32)));
        }
        // One permutation of one chunk in the range.
        nodes[4].bytes[10..12].copy_from_slice(&1u16.to_le_bytes());
        nodes[5].bytes[14..16].copy_from_slice(&1u16.to_le_bytes());
        nodes[6].bytes[4..8].copy_from_slice(&36u32.to_le_bytes());
        nodes.insert(0, Node { bytes: head, count: 1, size: 0x58, align: 4, fields });
        let drum = [7; 36];
        repo.put_raw(&drum).unwrap();
        let raws = vec![tags::repo::RawRes { origin: tags::repo::Origin::Local, len: 36, hash: tags::repo::sha256(&drum) }];
        let ugh = LooseTag { key: TagKey::new(cc(b"ugh!"), "invented\\gestalt"), body: Body::Tree(Tree { nodes, raws, ..Tree::default() }) };
        let mut drum = sound(snd("invented\\taken\\drum"), &[]);
        if let Body::Tree(t) = &mut drum.body {
            use tag_writers::sounds::convert::snd;
            t.nodes[0].bytes[snd::PROMOTION] = 0xff;
            t.nodes[0].bytes[snd::CUSTOM_PLAYBACK] = 0xff;
            t.nodes[0].bytes[snd::EXTRA_INFO..snd::EXTRA_INFO + 2].fill(0xff);
        }
        repo.put(&ugh).unwrap();
        repo.put(&drum).unwrap();
        let manifest = Manifest { map: "drums".into(), name: "drums".into(), tags: vec![(ugh.key, None), (drum.key, None)], ..Default::default() };
        repo.put_manifest(&manifest, b"header").unwrap();
        let levels = root.join("halo1/levels");
        std::fs::create_dir_all(&levels).unwrap();
        let level = "stem = \"glade\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\n\
             scenario = 'scnr:halo1\\levels\\glade'\n\n[variants]\n'snd!:halo1\\horn' = \"glade\"\n";
        std::fs::write(levels.join("glade.toml"), level).unwrap();
        root
    }

    /// Each sound comes with its rows and samples, whichever game it is of,
    /// two takes share the one they both name, and the map keeps the sounds
    /// it had.
    #[test]
    fn a_take_brings_its_sounds_with_their_samples() {
        use tag_writers::sounds::convert::snd;
        use tag_writers::sounds::gestalt::{ChunkPointer, SoundGestalt, UGH, blocks};
        let root = heard("heard");
        let mut set = base();
        let mut had = SoundGestalt::default();
        had.push(blocks::PITCH_RANGES, &[9; 12], false);
        had.install(&mut set, "invented\\gestalt").unwrap();
        let mut brought = Brought::new();
        let mut take = |set: &mut TagSet, path: &str| add(&root, set, &TagKey::new(cc(b"effe"), path), "halo1_glade", None, "tiny", &mut brought).unwrap();
        let cart = take(&mut set, "halo1\\cart");
        assert_eq!((cart.keys.len(), cart.sounds), (3, 2), "{:?}", cart.keys);
        // The horn is the map's by now, at the copy this level reads.
        let buggy = take(&mut set, "halo1\\buggy");
        assert_eq!((buggy.keys.len(), buggy.sounds), (2, 1), "{:?}", buggy.keys);

        let gestalt = SoundGestalt::from_set(&set).unwrap();
        assert_eq!(gestalt.element(blocks::PITCH_RANGES, 0), &[9; 12]);
        assert_eq!(set.slots.iter().filter(|s| s.tag.as_ref().is_some_and(|t| t.group == UGH)).count(), 1);
        let samples: Vec<u8> = gestalt
            .chunks
            .iter()
            .map(|c| match c.pointer {
                ChunkPointer::Local(id) => set.raw[id.0].bytes[0],
                _ => panic!("a chunk with no samples here"),
            })
            .collect();
        assert_eq!(samples.iter().copied().collect::<BTreeSet<u8>>(), BTreeSet::from([3, 5, 7]));
        let block = |path: &str| {
            let id = set.find(cc(b"snd!"), path).unwrap();
            match &set.tag(id).unwrap().payload {
                map::build::TagPayload::Built(b) => (id, b.clone()),
                _ => panic!("not built"),
            }
        };
        let range = |b: &map::build::Block| u16::from_le_bytes([b.bytes[snd::FIRST_PITCH_RANGE], b.bytes[snd::FIRST_PITCH_RANGE + 1]]);
        let (horn, skid, drum) = (block("halo1\\horn").1, block("halo1\\skid"), block("invented\\taken\\drum").1);
        assert_eq!(BTreeSet::from([range(&horn), range(&skid.1), range(&drum)]), BTreeSet::from([1, 2, 3]));
        // The sound the horn names past its header is still named.
        assert_eq!(horn.bytes.len() as u32, PAST + 4);
        assert!(horn.fixups.iter().any(|f| f.offset == PAST), "{:?}", horn.fixups);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The build says a take changed the map's gestalt, and the map it
    /// writes opens with the sounds in it.
    #[test]
    fn a_build_with_a_sounding_take_is_a_map_that_opens() {
        let root = heard("built");
        let bytes = base().build().unwrap().0;
        let packages = [takes("cart", "halo1\\cart", "halo1_glade"), takes("buggy", "halo1\\buggy", "halo1_glade")];
        let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
        let built = build_map_settled(&bytes, &packages, &target(), &BTreeSet::new(), Some(&mut assets)).unwrap();
        assert!(built.report.refused.is_empty(), "{:?}", built.report.refused);
        let map = Map::from_reader(std::io::Cursor::new(built.bytes)).unwrap();
        let has = |group: &[u8; 4]| map.tags().iter().filter(|t| t.group == cc(group)).count();
        assert_eq!(has(b"ugh!"), 1);
        assert!(built.report.added.iter().any(|k| k.path == "halo1\\skid"));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A map with something converted from the player's disc in it holds the
    /// mark that keeps it on their machine. The package, which only names
    /// it, does not.
    #[test]
    fn a_map_with_a_converted_take_is_marked_as_built_from_the_disc() {
        let root = heard("marked");
        let bytes = base().build().unwrap().0;
        let build = |package: Loaded| {
            let mut assets = OfMap::of_map(&bytes).with_tree(Some(&root));
            let built = build_map_settled(&bytes, &[package], &target(), &BTreeSet::new(), Some(&mut assets)).unwrap();
            assert!(built.report.refused.is_empty(), "{:?}", built.report.refused);
            disc_mark::holds(&built.bytes)
        };
        assert!(build(takes("cart", "halo1\\cart", "halo1_glade")));
        assert!(!build(takes("hit", HIT, "other")), "a Halo 2 map's own tag");
        let cart = takes("cart", "halo1\\cart", "halo1_glade");
        let files = cart.files.iter().map(|(name, bytes)| (name.as_str(), &bytes[..]));
        disc_mark::check_package(&cart.package.manifest, files, disc_mark::Way::Publish).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A map built from a package's own stack lays its taken sounds as they
    /// are stored; each then gets its rows in that map's gestalt.
    #[test]
    fn a_built_stacks_taken_sounds_get_their_rows() {
        use tag_writers::sounds::convert::snd;
        use tag_writers::sounds::gestalt::{SoundGestalt, blocks};
        let root = heard("settled");
        let cart = TagKey::new(cc(b"effe"), "halo1\\cart");
        let mut layer = donor::take_layer(&root, "halo1_glade", &cart, "tiny", &BTreeMap::new()).unwrap().unwrap().0;
        let mut set = base();
        for (path, len) in [("halo1\\horn", PAST + 4), ("halo1\\skid", PAST)] {
            set.add_tag(cc(b"snd!"), path, TagPayload::Built(map::build::Block::zeroed(len as usize))).unwrap();
        }
        settle_sounds(&root, &mut set, &mut layer, &[(cart, "halo1_glade".to_owned())], &BTreeSet::new()).unwrap();
        let gestalt = SoundGestalt::from_set(&set).unwrap();
        assert_eq!((gestalt.count(blocks::PITCH_RANGES), gestalt.chunks.len()), (2, 2));
        let first = |path: &str| {
            let id = set.find(cc(b"snd!"), path).unwrap();
            match &set.tag(id).unwrap().payload {
                TagPayload::Built(b) => b.bytes[snd::FIRST_PITCH_RANGE],
                _ => panic!("not built"),
            }
        };
        assert_eq!(BTreeSet::from([first("halo1\\horn"), first("halo1\\skid")]), BTreeSet::from([0, 1]));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What cannot be taken puts its package off for the map, by name, and
    /// the map is still built.
    #[test]
    fn a_take_that_cannot_be_made_leaves_its_package_off() {
        let root = tree("refused");
        let bytes = base().build().unwrap().0;
        let packages = [takes("loud", LOUD, "other"), takes("gone", HIT, "nowhere"), crate::tests::adds_c("fine")];
        let build = |tree: Option<&Path>| {
            let mut assets = OfMap::of_map(&bytes).with_tree(tree);
            build_map_settled(&bytes, &packages, &target(), &BTreeSet::new(), Some(&mut assets)).unwrap()
        };
        let built = build(Some(&root));
        let why = |id: &str| built.report.refused.iter().find(|r| r.package == id).map(|r| r.why.clone()).unwrap();
        assert!(why("loud").contains("bang"), "{}", why("loud"));
        assert!(why("gone").contains("nowhere"), "{}", why("gone"));
        assert_eq!(built.report.refused.len(), 2);
        assert!(names(&built.bytes).is_empty());

        let none = build(None).report.refused;
        assert!(none.iter().all(|r| r.why.contains("tag tree")) && none.len() == 2, "{none:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
