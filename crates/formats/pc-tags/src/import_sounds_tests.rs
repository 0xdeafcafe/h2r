//! [`settle`] on invented gestalts: a set holding a base gestalt and a base
//! sound, and an in-memory source holding the map's own gestalt and sounds.
use crate::import_sounds::{MEDIATYPE_AUDIO, SND, Settled, settle};
use map::build::{Block, TagPayload, TagSet};
use map::{CacheType, Map, TagGroup, TagId};
use std::collections::HashMap;
use std::io::Cursor;
use tag_writers::sounds::convert::snd;
use tag_writers::sounds::gestalt::{Chunk, ChunkPointer, SoundGestalt, UGH, blocks};
use tags::bytes::u16_at;
use tags::repo::{Body, Error, LooseTag, Node, Origin, RawRes, Region, Result, TagKey, TagSource, Tree, Value, sha256};

const BASE_CHUNK: &[u8] = b"invented base chunk bytes";
const A1: &[u8] = b"invented own chunk a1";
const A2: &[u8] = b"invented own chunk a2, longer";
const B1: &[u8] = b"invented own chunk b1";

/// A codec chunk as Vista holds it: the media-type header, then packets.
fn c1() -> Vec<u8> {
    let mut b = MEDIATYPE_AUDIO.to_vec();
    b.extend_from_slice(&[0x5a; 0x60]);
    b
}

fn own_gestalt_key() -> TagKey {
    TagKey::new(UGH, "invented\\own gestalt")
}
fn base_sound_key() -> TagKey {
    TagKey::new(SND, "invented\\base sound")
}
fn a_key() -> TagKey {
    TagKey::new(SND, "invented\\own a")
}
fn b_key() -> TagKey {
    TagKey::new(SND, "invented\\own b")
}
fn c_key() -> TagKey {
    TagKey::new(SND, "invented\\own codec")
}

fn put16(b: &mut [u8], at: usize, v: u16) {
    b[at..at + 2].copy_from_slice(&v.to_le_bytes());
}

/// A `snd!`: one pitch range, no promotion, custom playback or extra info.
fn header(encoding: u8, compression: u8, playback: u16, range: u16, scale: u8) -> Vec<u8> {
    let mut h = vec![0u8; snd::LEN];
    h[snd::SAMPLE_RATE] = 1;
    h[snd::ENCODING] = encoding;
    h[snd::COMPRESSION] = compression;
    put16(&mut h, snd::PLAYBACK, playback);
    put16(&mut h, snd::FIRST_PITCH_RANGE, range);
    h[snd::PITCH_RANGE_COUNT] = 1;
    h[snd::SCALE] = scale;
    h[snd::PROMOTION] = 0xff;
    h[snd::CUSTOM_PLAYBACK] = 0xff;
    put16(&mut h, snd::EXTRA_INFO, 0xffff);
    h
}

/// A pitch range: its name, parameters and permutations.
fn range(name: u16, params: u16, perm: u16, perms: u16) -> Vec<u8> {
    let mut e = vec![0u8; 12];
    put16(&mut e, 0, name);
    put16(&mut e, 2, params);
    put16(&mut e, 8, perm);
    put16(&mut e, 10, perms);
    e
}

/// A permutation: its name and chunks.
fn perm(name: u16, chunk: u16, chunks: u16) -> Vec<u8> {
    let mut e = vec![0u8; 16];
    put16(&mut e, 0, name);
    e[2] = 0x7e;
    put16(&mut e, 12, chunk);
    put16(&mut e, 14, chunks);
    e
}

fn res(bytes: &[u8]) -> RawRes {
    RawRes {
        origin: Origin::Local,
        len: bytes.len() as u32,
        hash: sha256(bytes),
    }
}

fn node(bytes: Vec<u8>, stride: u32, fields: Vec<(u32, Value)>) -> Node {
    Node {
        count: bytes.len() as u32 / stride,
        bytes,
        size: stride,
        align: 4,
        fields,
    }
}

/// The map's own gestalt, as the import serves it: sound A (two chunks),
/// sound B (one) and the codec sound (one, behind a media-type header).
fn own_gestalt() -> LooseTag {
    let mut playbacks = vec![0x11; 0x38];
    playbacks.extend([0x22; 0x38]);
    let ranges = [range(0, 0, 0, 1), range(2, 1, 1, 1), range(2, 1, 2, 1)].concat();
    let perms = [perm(1, 0, 2), perm(2, 2, 1), perm(2, 3, 1)].concat();
    let mut chunks = vec![0u8; 4 * 12];
    for (k, b) in [A1, A2, B1, &c1()[..]].iter().enumerate() {
        chunks[k * 12 + 4..k * 12 + 8].copy_from_slice(&(b.len() as u32).to_le_bytes());
        chunks[k * 12 + 8..k * 12 + 12].copy_from_slice(&u32::MAX.to_le_bytes());
    }
    let mut root_fields = Vec::new();
    let order = [
        blocks::PLAYBACKS,
        blocks::SCALES,
        blocks::IMPORT_NAMES,
        blocks::PITCH_RANGE_PARAMETERS,
        blocks::PITCH_RANGES,
        blocks::PERMUTATIONS,
        blocks::CHUNKS,
    ];
    for (n, i) in order.iter().enumerate() {
        root_fields.push(((i * 8) as u32, Value::Block(n as u32 + 1)));
    }
    let names = ["own a", "own a perm", "own b"];
    LooseTag {
        key: own_gestalt_key(),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                node(vec![0; 0x58], 0x58, root_fields),
                node(playbacks, 0x38, Vec::new()),
                node(vec![0x33; 0x14], 0x14, Vec::new()),
                node(
                    vec![0; 12],
                    4,
                    names
                        .iter()
                        .enumerate()
                        .map(|(k, s)| ((k * 4) as u32, Value::String((*s).into())))
                        .collect(),
                ),
                node([[0xa2; 10], [0xa3; 10]].concat(), 10, Vec::new()),
                node(ranges, 12, Vec::new()),
                node(perms, 16, Vec::new()),
                node(chunks, 12, (0..4).map(|k| (k * 12, Value::Raw(k))).collect()),
            ],
            raws: vec![res(A1), res(A2), res(B1), res(&c1())],
            losses: Vec::new(),
        }),
    }
}

fn sound(key: TagKey, bytes: Vec<u8>) -> LooseTag {
    LooseTag {
        key,
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![node(bytes, snd::LEN as u32, Vec::new())],
            raws: Vec::new(),
            losses: Vec::new(),
        }),
    }
}

fn a_header() -> Vec<u8> {
    header(0, 1, 0, 0, 0)
}
fn b_header() -> Vec<u8> {
    header(1, 1, 1, 1, 0)
}
fn c_header() -> Vec<u8> {
    header(2, 1, 1, 2, 0)
}
fn base_header() -> Vec<u8> {
    header(0, 1, 0, 0, 0)
}

/// The import: the own gestalt and sounds, and their resources.
struct Mem {
    tags: Vec<LooseTag>,
    raws: HashMap<[u8; 32], Vec<u8>>,
}

impl TagSource for Mem {
    fn keys(&self) -> Vec<TagKey> {
        self.tags.iter().map(|t| t.key.clone()).collect()
    }
    fn read(&mut self, key: &TagKey) -> Result<Option<LooseTag>> {
        Ok(self.tags.iter().find(|t| &t.key == key).cloned())
    }
    fn raw(&mut self, r: &RawRes) -> Result<Vec<u8>> {
        self.raws
            .get(&r.hash)
            .cloned()
            .ok_or_else(|| Error::Invalid("no such raw".into()))
    }
    fn groups(&self) -> Vec<TagGroup> {
        map::target::retail_groups()
    }
}

fn src() -> Mem {
    Mem {
        tags: vec![
            own_gestalt(),
            sound(a_key(), a_header()),
            sound(b_key(), b_header()),
            sound(c_key(), c_header()),
        ],
        raws: [A1, A2, B1, &c1()[..]].iter().map(|b| (sha256(b), b.to_vec())).collect(),
    }
}

/// The set `from_source` leaves: the base's gestalt (one sound's rows, one
/// chunk) and its sound, and the own sounds with their own indices.
fn base_set() -> (TagSet, HashMap<TagKey, TagId>) {
    let mut set = TagSet::new(CacheType::Multiplayer, "invented", "invented\\scenario");
    let mut g = SoundGestalt::default();
    g.flat[blocks::PLAYBACKS] = vec![0xb0; 0x38];
    g.flat[blocks::SCALES] = vec![0xb1; 0x14];
    g.flat[blocks::IMPORT_NAMES] = set.intern("base name").unwrap().to_le_bytes().to_vec();
    g.flat[blocks::PITCH_RANGE_PARAMETERS] = vec![0xb2; 10];
    g.flat[blocks::PITCH_RANGES] = range(0, 0, 0, 1);
    g.flat[blocks::PERMUTATIONS] = perm(0, 0, 1);
    let raw = set.add_raw(BASE_CHUNK.to_vec(), 0x200);
    g.chunks.push(Chunk {
        pointer: ChunkPointer::Local(raw),
        size: BASE_CHUNK.len() as u32,
        runtime: u32::MAX,
    });
    g.install(&mut set, "invented\\base gestalt").unwrap();
    set.add_group(SND, None, None);
    let mut ids = HashMap::new();
    for (key, bytes) in [
        (base_sound_key(), base_header()),
        (a_key(), a_header()),
        (b_key(), b_header()),
        (c_key(), c_header()),
    ] {
        let id = set.add_tag(SND, &key.path, TagPayload::Built(Block::new(bytes))).unwrap();
        ids.insert(key, id);
    }
    (set, ids)
}

fn built_bytes(set: &TagSet, id: TagId) -> Vec<u8> {
    match &set.tag(id).unwrap().payload {
        TagPayload::Built(b) => b.bytes.clone(),
        other => panic!("not built: {other:?}"),
    }
}

#[test]
fn two_own_sounds_land_after_the_base_rows() {
    let (mut set, ids) = base_set();
    let mut src = src();
    let got = settle(&mut set, &mut src, &own_gestalt_key(), &[a_key(), b_key()]).unwrap();
    let bytes = (A1.len() + A2.len() + B1.len()) as u64;
    assert_eq!(got, Settled { sounds: 2, chunks: 3, bytes });

    let (out, _) = set.build().unwrap();
    let mut m = Map::from_reader(Cursor::new(out)).unwrap();
    let ugh = m.tags().iter().find(|t| t.group == UGH).unwrap().clone();
    let g = SoundGestalt::decode(&m.read_tag_bytes(ugh.id).unwrap(), ugh.location.unwrap().address).unwrap();
    assert_eq!(m.tags().iter().filter(|t| t.group == UGH).count(), 1, "one gestalt");
    assert_eq!(g.count(blocks::PLAYBACKS), 3);
    assert_eq!(g.count(blocks::SCALES), 2, "the own sounds share one scale");
    assert_eq!(g.count(blocks::PITCH_RANGES), 3);
    assert_eq!(g.count(blocks::PERMUTATIONS), 3);
    assert_eq!(g.chunks.len(), 4, "the codec sound's chunk is not copied");

    let a = m.read_tag_bytes(ids[&a_key()]).unwrap();
    let b = m.read_tag_bytes(ids[&b_key()]).unwrap();
    assert_eq!((u16_at(&a, snd::PLAYBACK), u16_at(&a, snd::FIRST_PITCH_RANGE), a[snd::SCALE]), (1, 1, 1));
    assert_eq!((u16_at(&b, snd::PLAYBACK), u16_at(&b, snd::FIRST_PITCH_RANGE), b[snd::SCALE]), (2, 2, 1));
    assert_eq!(&a[..6], &a_header()[..6], "flags and codec bytes kept");

    // Each sound's range, permutation and chunks, read back from the map.
    let chunk_bytes = |m: &mut Map<Cursor<Vec<u8>>>, c: &Chunk| match c.pointer {
        ChunkPointer::Stored(p) => m.read_file_range(u64::from(p), u64::from(c.size & 0x7fff_ffff)).unwrap(),
        ChunkPointer::Local(_) => panic!("a built map holds stored pointers"),
    };
    for (r, want) in [(1usize, vec![A1, A2]), (2, vec![B1])] {
        let range = g.element(blocks::PITCH_RANGES, r).to_vec();
        let p = u16_at(&range, 8) as usize;
        assert_eq!((p, u16_at(&range, 10)), (r, 1));
        let perm = g.element(blocks::PERMUTATIONS, p).to_vec();
        let first = u16_at(&perm, 12) as usize;
        assert_eq!(u16_at(&perm, 14) as usize, want.len());
        for (k, w) in want.iter().enumerate() {
            let c = g.chunks[first + k];
            assert_eq!(chunk_bytes(&mut m, &c), *w, "range {r} chunk {k}");
        }
    }
    assert_eq!(chunk_bytes(&mut m, &g.chunks[0]), BASE_CHUNK);
}

#[test]
fn a_base_sound_is_untouched() {
    let (mut set, ids) = base_set();
    let base = SoundGestalt::from_set(&set).unwrap();
    settle(&mut set, &mut src(), &own_gestalt_key(), &[a_key(), b_key()]).unwrap();
    assert_eq!(built_bytes(&set, ids[&base_sound_key()]), base_header());
    let after = SoundGestalt::from_set(&set).unwrap();
    for i in [blocks::PLAYBACKS, blocks::SCALES, blocks::PITCH_RANGES, blocks::PERMUTATIONS] {
        assert_eq!(after.element(i, 0), base.element(i, 0), "block {i} row 0");
    }
    assert_eq!(after.chunks[0], base.chunks[0]);
}

#[test]
fn the_vista_codec_sound_is_refused_by_name() {
    let (mut set, ids) = base_set();
    let before = SoundGestalt::from_set(&set).unwrap();
    let err = settle(&mut set, &mut src(), &own_gestalt_key(), &[a_key(), c_key()])
        .unwrap_err()
        .to_string();
    assert!(err.contains(&c_key().to_string()), "{err}");
    assert!(err.contains("media-type header"), "{err}");
    assert!(!err.contains(&a_key().to_string()), "{err}");
    assert_eq!(SoundGestalt::from_set(&set).unwrap(), before, "nothing merged");
    assert_eq!(built_bytes(&set, ids[&a_key()]), a_header());
}

#[test]
fn no_own_sounds_settle_nothing() {
    let (mut set, _) = base_set();
    let before = SoundGestalt::from_set(&set).unwrap();
    let got = settle(&mut set, &mut src(), &own_gestalt_key(), &[]).unwrap();
    assert_eq!(got, Settled::default());
    assert_eq!(SoundGestalt::from_set(&set).unwrap(), before);
}
