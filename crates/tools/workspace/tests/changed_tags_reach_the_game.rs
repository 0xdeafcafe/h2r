//! A package with a changed tag of each common kind, laid over the disc's
//! map as a boot does it: the package's folder is read into the game's set
//! (`GameSet::read`), the set becomes the rewrite the boot mounts
//! (`serve::rewrite`, cached under the data folder), and the map is read
//! through the VFS over a read only disc. The values are then read back in
//! the two ways the game reads them: words at their fixed offsets from the
//! tag's address, and the simulation's own typed records (`sim_tags`).
//! The map is invented. No disc bytes.

// The tag definitions for these tests (`tags::defs::install`).
tag_defs_data::install_for_tests!();

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use game_values::areas::Home;
use map::build::{Block, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, TagId};
use sim_tags::generated as game;
use sim_tags::{Decode, Fault, TagBytes, TagLoc};
use tags::defs::{Defs, Record, StructDef, Target, Val, default_record, to_built};
use tags::localization::{Language, Localization, StringId};
use tags::registry::{Kind, Registry};
use tags::repo::TagKey;
use vfs::{Backend, BasicInfo, DirectoryEntry, Error, Metadata, Result, RewriteBackend, VolumeInfo};
use workspace::{GameSet, KitInputs, PackageRewrite};

const MAP: &str = "maps\\tiny.map";
const HELLO: u32 = 0x0500_0001;
const BYE: u32 = 0x0300_0002;

fn cc(s: &str) -> FourCC {
    FourCC(s.as_bytes().try_into().expect("four characters"))
}

// ------------------------------------------------------------ the disc

/// The definition's own values, with `(path, value)` set and one element
/// added to each of `lists`, in order.
fn record(def: &StructDef, lists: &[&str], set: &[(&str, Val)]) -> Record {
    let mut rec = default_record(def);
    for path in lists {
        let child = plain_child(def, path);
        let Some(Val::Block(rows)) = rec.at_mut(path) else {
            panic!("{path} is not a list");
        };
        rows.push(default_record(child));
    }
    for (path, value) in set {
        *rec.at_mut(path).unwrap_or_else(|| panic!("no {path}")) = value.clone();
    }
    rec
}

fn plain_child<'d>(def: &'d StructDef, path: &str) -> &'d StructDef {
    let mut plain = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '[' => inside = true,
            ']' => inside = false,
            c if !inside => plain.push(c),
            _ => {}
        }
    }
    def.child(&plain).unwrap_or_else(|| panic!("{path} is not a list of the definition"))
}

fn link(tag: &str) -> Val {
    let (group, path) = tag.split_once(':').unwrap();
    Val::Ref {
        group: cc(group).as_u32(),
        target: Target::Key(TagKey::new(cc(group), path)),
    }
}

/// The disc's map: one tag of each common kind, and the tags they point to.
fn disc_map() -> Vec<u8> {
    let f = Val::Float;
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    let rows: &[(&str, &[&str], &[(&str, Val)])] = &[
        ("jpt!:invented\\hit\\old", &[], &[("damage_lower_bound", f(4.0))]),
        ("jpt!:invented\\hit\\new", &[], &[("damage_lower_bound", f(6.0))]),
        ("hlmt:invented\\thing", &[], &[("disappear_distance", f(20.0))]),
        ("bipd:invented\\person", &[], &[("jump_velocity", f(2.0))]),
        ("vehi:invented\\car", &["seats"], &[("maximum_forward_speed", f(7.0))]),
        (
            "weap:invented\\gun",
            &[],
            &[("ready_time", f(1.0)), ("player_melee_damage", link("jpt!:invented\\hit\\old"))],
        ),
        ("proj:invented\\bullet", &[], &[("initial_velocity", f(50.0))]),
        ("eqip:invented\\pickup", &[], &[("powerup_time", f(30.0))]),
        ("shad:invented\\paint", &[], &[]),
        (
            "effe:invented\\bang",
            &["events", "events"],
            &[("events[0].skip_fraction", f(0.25)), ("events[1].skip_fraction", f(0.5))],
        ),
        ("deca:invented\\mark", &[], &[("radius", Val::List(vec![f(1.0), f(2.0)]))]),
        ("ligh:invented\\lamp", &[], &[("radius", f(3.0))]),
        ("lsnd:invented\\hum", &["tracks"], &[("tracks[0].fade_in", f(0.5))]),
        ("snd!:invented\\beep", &[], &[]),
        ("bitm:invented\\picture", &[], &[("bump_height", f(0.1))]),
        (
            "itmc:invented\\choice",
            &["entries", "entries"],
            &[("entries[0].weight", f(1.0)), ("entries[1].weight", f(2.0))],
        ),
        ("char:invented\\mind", &[], &[]),
        ("nhdt:invented\\hud", &["bitmap_widgets"], &[]),
        (
            "matg:globals\\globals",
            &["player_information"],
            &[("player_information[0].run_forward", f(2.25))],
        ),
    ];
    // Names first, so a link finds the tag it names wherever that is.
    for (tag, ..) in rows {
        set.add_group(cc(tag.split_once(':').unwrap().0), None, None);
    }
    for (tag, lists, values) in rows {
        let (group, path) = tag.split_once(':').unwrap();
        let def = Defs::builtin().group(cc(group)).expect("a known kind");
        let rec = record(def, lists, values);
        let mut block = to_built(def, &rec, &mut |k: &TagKey| set.find(k.group, &k.path))
            .unwrap_or_else(|e| panic!("{tag}: {e}"));
        if group == "matg" {
            words(&mut set, &mut block);
        }
        let id = set.add_tag(cc(group), path, TagPayload::Built(block)).unwrap();
        if group == "matg" {
            set.globals = id;
        }
    }
    set.build().expect("the invented map builds").0
}

/// The words of the map: two lines in English, where the globals point.
fn words(set: &mut TagSet, globals: &mut Block) {
    let (mut index, mut text) = (Vec::new(), Vec::new());
    for (id, line) in [(HELLO, "Hello"), (BYE, "Bye")] {
        index.extend(id.to_le_bytes());
        index.extend((text.len() as u32).to_le_bytes());
        text.extend(line.as_bytes());
        text.push(0);
    }
    globals.put_u32(0x190, 2).put_u32(0x194, text.len() as u32);
    let (index, text) = (set.add_raw(index, 4), set.add_raw(text, 4));
    globals.raw(0x198, RawRef::Local(index)).raw(0x19c, RawRef::Local(text));
}

/// One map file, served by offset, as the disc serves it.
struct Disc(Arc<Vec<u8>>);

impl Backend for Disc {
    fn read_only(&self) -> bool {
        true
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        let dir = path.is_empty() || path.eq_ignore_ascii_case("maps");
        if !dir && !path.eq_ignore_ascii_case(MAP) {
            return Err(Error::ObjectNameNotFound);
        }
        let len = if dir { 0 } else { self.0.len() as u64 };
        Ok(Metadata {
            basic: BasicInfo {
                attributes: vfs::ATTR_READONLY | if dir { vfs::ATTR_DIRECTORY } else { 0 },
                ..Default::default()
            },
            end_of_file: len,
            allocation_size: len,
        })
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        if !path.eq_ignore_ascii_case(MAP) {
            return Err(Error::ObjectNameNotFound);
        }
        let start = (offset as usize).min(self.0.len());
        let n = (self.0.len() - start).min(buffer.len());
        buffer[..n].copy_from_slice(&self.0[start..start + n]);
        Ok(n)
    }
    fn read_directory(&mut self, _: &str) -> Result<Vec<DirectoryEntry>> {
        Ok(Vec::new())
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        Err(Error::NotSupported)
    }
}

// ------------------------------------------------------------ the start

/// A data folder of its own, gone when the test ends.
struct Data(PathBuf);

impl Data {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("changed-tags-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// The package `mine`, as ick leaves it on the disk: one edits file a
    /// tag, each named by its tag.
    fn save(&self, edits: &[(&str, &str)]) {
        let files: Vec<_> = edits
            .iter()
            .enumerate()
            .map(|(i, (tag, lines))| (format!("edits/{i}.yaml"), format!("- tag: '{tag}'\n{lines}")))
            .collect();
        let items: Vec<_> = files
            .iter()
            .zip(edits)
            .map(|((file, text), (tag, _))| ("edits", file.as_str(), Some(*tag), text.as_bytes()))
            .collect();
        self.save_items(&items);
    }

    /// The package `mine` of these items: kind, file, tag and the file's bytes.
    fn save_items(&self, items: &[(&str, &str, Option<&str>, &[u8])]) {
        let dir = self.0.join("packages/mine");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\n".to_owned();
        for (kind, file, tag, bytes) in items {
            manifest += &format!("[[item]]\nkind = \"{kind}\"\nsource = \"{file}\"\nmaps = \"all\"\n");
            if let Some(tag) = tag {
                manifest += &format!("tag = '{tag}'\n");
            }
            let path = dir.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        std::fs::write(dir.join("package.toml"), manifest).unwrap();
    }
}

impl Drop for Data {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Start the game on `disc` with the packages of `data`, and read the map it
/// is handed. The record of the map comes with it.
fn start(disc: &Arc<Vec<u8>>, data: &Path) -> (Loaded, workspace::ServedMap) {
    let set = GameSet::read(Vec::new(), data, &|_| true);
    assert!(set.problems.is_empty(), "{:?}", set.problems);
    let strict = workspace::serve::strict(&set);
    let packages: Arc<[workspace::Loaded]> = set.on.into_iter().map(|e| e.loaded).collect();
    let rewrite: PackageRewrite =
        workspace::serve::rewrite(packages, strict, KitInputs::default()).with_cache(data);
    let served = rewrite.served();
    let mut drive = RewriteBackend::new(Disc(Arc::clone(disc)), rewrite);
    let mut bytes = vec![0; drive.stat(MAP).unwrap().end_of_file as usize];
    let mut at = 0;
    while at < bytes.len() {
        let n = drive.read_at(MAP, at as u64, &mut bytes[at..]).unwrap();
        assert!(n > 0, "the map ended early at {at:#x}");
        at += n;
    }
    let record = served.lock().unwrap().get("tiny").cloned().unwrap_or_default();
    (Loaded::new(bytes), record)
}

/// The map in the game's memory: its tags at the addresses their own
/// pointers use.
struct Loaded {
    bytes: Vec<u8>,
    map: Map<Cursor<Vec<u8>>>,
}

impl Loaded {
    fn new(bytes: Vec<u8>) -> Self {
        let map = Map::from_reader(Cursor::new(bytes.clone())).expect("the game takes the map");
        Self { bytes, map }
    }

    fn id(&self, tag: &str) -> TagId {
        let (group, path) = tag.split_once(':').unwrap();
        self.map
            .tags()
            .iter()
            .find(|t| t.group == cc(group) && t.name.as_deref() == Some(path))
            .unwrap_or_else(|| panic!("{tag} is not in the map"))
            .id
    }

    fn address(&self, tag: &str) -> u32 {
        self.map.tag(self.id(tag)).unwrap().index_address
    }

    fn word(&self, at: u32) -> u32 {
        let mut b = [0; 4];
        self.read(at, &mut b).unwrap_or_else(|e| panic!("{e:?}"));
        u32::from_le_bytes(b)
    }

    /// The word at `offset` of the element `path` leads to: each step is
    /// (offset of the list, element, bytes an element).
    fn at(&self, tag: &str, path: &[(u32, u32, u32)], offset: u32) -> u32 {
        let mut base = self.address(tag);
        for &(list, index, stride) in path {
            let count = self.word(base + list);
            assert!(index < count, "{tag}: element {index} of {count}");
            base = self.word(base + list + 4) + index * stride;
        }
        self.word(base + offset)
    }

    fn float(&self, tag: &str, path: &[(u32, u32, u32)], offset: u32) -> f32 {
        f32::from_bits(self.at(tag, path, offset))
    }

    /// The name a string ID word stands for.
    fn name(&self, id: u32) -> &str {
        self.map.strings()[(id & 0xffff) as usize].as_deref().expect("a name")
    }

    /// The simulation's record of `tag`.
    fn sim<T: Decode>(&self, tag: &str) -> T {
        T::decode(self, self.address(tag)).unwrap_or_else(|e| panic!("{tag}: {e:?}"))
    }
}

impl TagBytes for Loaded {
    fn tag_count(&self) -> u32 {
        self.map.index_slots()
    }
    fn locate(&self, index: u16) -> std::result::Result<Option<TagLoc>, Fault> {
        Ok(self.map.tags().iter().find(|t| t.id.0 as u16 == index).map(|t| TagLoc {
            datum: t.id.0,
            group: t.group.0,
            address: t.index_address,
        }))
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> std::result::Result<(), Fault> {
        let len = buf.len() as u32;
        let from = self.map.file_offset(at, len).map_err(|_| Fault::Read { at, len })? as usize;
        buf.copy_from_slice(&self.bytes[from..from + buf.len()]);
        Ok(())
    }
}

// ------------------------------------------------------------ the package

/// One change of each common kind: what a page of ick writes.
const CHANGES: &[(&str, &str)] = &[
    (
        "jpt!:invented\\hit\\old",
        "  set:\n    - {path: damage_lower_bound, from: 4.0, value: 9.5}\n    - {path: category, value: grenade}\n    - {path: damage_flags, value: [can_cause_headshots, skips_shields]}\n",
    ),
    ("hlmt:invented\\thing", "  set:\n    - {path: disappear_distance, from: 20.0, value: 80.0}\n    - {path: lod_distances, value: [1.0, 2.0, 3.0, 4.0, 5.0]}\n"),
    ("bipd:invented\\person", "  set:\n    - {path: jump_velocity, from: 2.0, value: 3.5}\n"),
    (
        "vehi:invented\\car",
        "  block:\n    - {path: seats, op: add, like: 0}\n  set:\n    - {path: maximum_forward_speed, from: 7.0, value: 11.0}\n    - {path: 'seats[1].label', value: back_seat}\n    - {path: 'seats[1].flags', value: [gunner]}\n",
    ),
    (
        "weap:invented\\gun",
        "  set:\n    - {path: ready_time, from: 1.0, value: 0.25}\n    - {path: player_melee_damage, value: 'jpt!:invented\\hit\\new'}\n    - {path: weapon_name, value: a_brand_new_name}\n",
    ),
    ("proj:invented\\bullet", "  set:\n    - {path: initial_velocity, from: 50.0, value: 75.0}\n"),
    ("eqip:invented\\pickup", "  set:\n    - {path: powerup_time, from: 30.0, value: 45.0}\n"),
    ("shad:invented\\paint", "  set:\n    - {path: material_name, value: wet_paint}\n"),
    (
        "effe:invented\\bang",
        "  block:\n    - {path: events, op: move, index: 1, to: 0}\n    - {path: events, op: add}\n  set:\n    - {path: 'events[2].skip_fraction', value: 0.75}\n",
    ),
    ("deca:invented\\mark", "  set:\n    - {path: radius, from: [1.0, 2.0], value: [4.0, 5.0]}\n    - {path: colour_lower, value: [0.25, 0.5, 1.0]}\n"),
    ("ligh:invented\\lamp", "  set:\n    - {path: radius, from: 3.0, value: 12.0}\n    - {path: kind, value: frustum}\n"),
    ("lsnd:invented\\hum", "  set:\n    - {path: 'tracks[0].fade_in', from: 0.5, value: 2.0}\n"),
    ("snd!:invented\\beep", "  set:\n    - {path: sound_class, value: weapon_fire}\n"),
    ("bitm:invented\\picture", "  set:\n    - {path: bump_height, value: 0.4}\n"),
    ("itmc:invented\\choice", "  block:\n    - {path: entries, op: remove, index: 0}\n  set:\n    - {path: 'entries[0].object', value: 'weap:invented\\gun'}\n"),
    ("char:invented\\mind", "  set:\n    - {path: unit, value: 'bipd:invented\\person'}\n"),
    ("nhdt:invented\\hud", "  set:\n    - {path: 'bitmap_widgets[0].input_1', value: 16}\n"),
    ("matg:globals\\globals", "  set:\n    - {path: 'player_information[0].run_forward', from: 2.25, value: 4.5}\n"),
];

const PLAYER: (u32, u32, u32) = (0x130, 0, 0x11c);

/// Every changed value, where the game's code reads it.
fn changed(m: &Loaded) {
    let old = "jpt!:invented\\hit\\old";
    assert_eq!(m.float(old, &[], 0x1c), 9.5, "damage");
    assert_eq!(m.at(old, &[], 0x10) >> 16, 3, "damage category");
    assert_eq!(m.at(old, &[], 0x14), 1 << 1 | 1 << 9, "damage flags");
    let hit: game::Jpt = m.sim(old);
    assert_eq!((hit.damage_lower_bound, hit.category), (9.5, 3));

    let thing = "hlmt:invented\\thing";
    assert_eq!(m.float(thing, &[], 0x28), 80.0);
    let model: game::Hlmt = m.sim(thing);
    assert_eq!(model.lod_distances, [1.0, 2.0, 3.0, 4.0, 5.0]);

    assert_eq!(m.float("bipd:invented\\person", &[], 0x1f8), 3.5, "jump");
    assert_eq!(m.sim::<game::Bipd>("bipd:invented\\person").jump_velocity, 3.5);

    let car = "vehi:invented\\car";
    assert_eq!(m.float(car, &[], 0x1f4), 11.0, "speed");
    assert_eq!(m.at(car, &[], 0x1c8), 2, "seats");
    assert_eq!(m.at(car, &[(0x1c8, 1, 0xb0)], 0), 1 << 3, "the new seat's flags");
    assert_eq!(m.name(m.at(car, &[(0x1c8, 1, 0xb0)], 4)), "back_seat");
    assert_eq!(m.at(car, &[(0x1c8, 0, 0xb0)], 0), 0, "the first seat is as it was");
    let drive: game::Vehi = m.sim(car);
    assert_eq!((drive.maximum_forward_speed, drive.seats.len()), (11.0, 2));

    let gun = "weap:invented\\gun";
    assert_eq!(m.float(gun, &[], 0x13c), 0.25, "ready time");
    assert_eq!(m.at(gun, &[], 0x18c), cc("jpt!").as_u32(), "the link's kind");
    assert_eq!(m.at(gun, &[], 0x190), m.id("jpt!:invented\\hit\\new").0, "the link");
    assert_eq!(m.name(m.at(gun, &[], 0x28c)), "a_brand_new_name");
    let weapon: game::Weap = m.sim(gun);
    assert_eq!(weapon.player_melee_damage.datum, m.id("jpt!:invented\\hit\\new").0);
    assert_eq!(m.name(weapon.weapon_name.0), "a_brand_new_name");

    assert_eq!(m.float("proj:invented\\bullet", &[], 0x17c), 75.0);
    assert_eq!(m.sim::<game::Proj>("proj:invented\\bullet").initial_velocity, 75.0);
    assert_eq!(m.float("eqip:invented\\pickup", &[], 0x130), 45.0);
    assert_eq!(m.sim::<game::Eqip>("eqip:invented\\pickup").powerup_time, 45.0);
    assert_eq!(m.name(m.sim::<game::Shad>("shad:invented\\paint").material_name.0), "wet_paint");

    let bang = "effe:invented\\bang";
    assert_eq!(m.at(bang, &[], 0x14), 3, "moments");
    let skips = [0, 1, 2].map(|i| m.float(bang, &[(0x14, i, 0x38)], 4));
    assert_eq!(skips, [0.5, 0.25, 0.75], "the second stands first and the new one last");

    let mark = "deca:invented\\mark";
    let floats = |from: u32, n: u32| (0..n).map(|i| m.float(mark, &[], from + 4 * i)).collect::<Vec<_>>();
    assert_eq!(floats(0x10, 2), [4.0, 5.0], "a mark's size");
    assert_eq!(floats(0x1c, 3), [0.25, 0.5, 1.0], "a mark's colour");

    assert_eq!(m.float("ligh:invented\\lamp", &[], 0x18), 12.0);
    assert_eq!(m.at("ligh:invented\\lamp", &[], 4) & 0xffff, 2, "the lamp's shape");
    assert_eq!(m.float("lsnd:invented\\hum", &[(0x1c, 0, 0x58)], 0xc), 2.0);
    assert_eq!(m.at("snd!:invented\\beep", &[], 0) >> 16 & 0xff, 4, "the sound's class");
    assert_eq!(m.float("bitm:invented\\picture", &[], 0x10), 0.4);

    let choice = "itmc:invented\\choice";
    assert_eq!(m.at(choice, &[], 0), 1, "one entry is left");
    assert_eq!(m.float(choice, &[(0, 0, 0x10)], 0), 2.0, "and it is the second");
    assert_eq!(m.at(choice, &[(0, 0, 0x10)], 8), m.id(gun).0);
    assert_eq!(m.at("char:invented\\mind", &[], 0x10), m.id("bipd:invented\\person").0);
    assert_eq!(m.at("nhdt:invented\\hud", &[(8, 0, 0x64)], 4) & 0xff, 16);
    assert_eq!(m.float("matg:globals\\globals", &[PLAYER], 0x2c), 4.5, "how fast people run");
}

/// The disc's own values, at the same places.
fn as_the_disc(m: &Loaded) {
    assert_eq!(m.float("jpt!:invented\\hit\\old", &[], 0x1c), 4.0);
    assert_eq!(m.float("bipd:invented\\person", &[], 0x1f8), 2.0);
    assert_eq!(m.at("vehi:invented\\car", &[], 0x1c8), 1);
    assert_eq!(m.at("weap:invented\\gun", &[], 0x190), m.id("jpt!:invented\\hit\\old").0);
    assert_eq!(m.at("effe:invented\\bang", &[], 0x14), 2);
    assert_eq!(m.at("itmc:invented\\choice", &[], 0), 2);
    assert_eq!(m.float("matg:globals\\globals", &[PLAYER], 0x2c), 2.25);
}

/// Breaks when a changed value is lost, or lands anywhere but where the game
/// reads it, for any of the eighteen kinds; or when a later start serves
/// other bytes than the first.
#[test]
fn a_changed_tag_of_each_common_kind_is_what_the_game_reads() {
    let disc = Arc::new(disc_map());
    let data = Data::new("each");
    let (plain, _) = start(&disc, &data.0);
    as_the_disc(&plain);
    assert!(plain.bytes == *disc, "with no package the disc's own bytes are served");

    data.save(CHANGES);
    let (first, record) = start(&disc, &data.0);
    assert_eq!(record.packages, ["mine"]);
    assert!(record.refused.is_empty() && record.error.is_none(), "{record:?}");
    assert_eq!((record.added, record.changed, record.builds), (0, CHANGES.len(), 1));
    changed(&first);
    // What nobody changed: the tag the new link names, and every tag's
    // identity, which scripts, saves and the other tags hold.
    assert_eq!(first.float("jpt!:invented\\hit\\new", &[], 0x1c), 6.0);
    for (a, b) in plain.map.tags().iter().zip(first.map.tags()) {
        assert_eq!((a.id, a.group, &a.name), (b.id, b.group, &b.name));
    }

    let (second, record) = start(&disc, &data.0);
    assert_eq!((record.hits, record.builds), (1, 0), "the second start builds nothing");
    assert!(second.bytes == first.bytes);
}

/// Breaks when a start keeps an older build after the package was changed,
/// switched off, or emptied.
#[test]
fn the_next_start_has_the_package_as_it_is_now() {
    let disc = Arc::new(disc_map());
    let data = Data::new("next");
    let person = "bipd:invented\\person";
    let jump = |v: f32| format!("  set:\n    - {{path: jump_velocity, value: {v:?}}}\n");
    data.save(&[(person, &jump(3.5))]);
    assert_eq!(start(&disc, &data.0).0.float(person, &[], 0x1f8), 3.5);
    data.save(&[(person, &jump(5.0))]);
    assert_eq!(start(&disc, &data.0).0.float(person, &[], 0x1f8), 5.0);

    std::fs::write(data.0.join("packages/set.toml"), "off = [\"mine\"]\n").unwrap();
    assert!(start(&disc, &data.0).0.bytes == *disc, "off is as if it were not there");
    std::fs::remove_file(data.0.join("packages/set.toml")).unwrap();
    assert_eq!(start(&disc, &data.0).0.float(person, &[], 0x1f8), 5.0);

    data.save(&[]);
    assert!(start(&disc, &data.0).0.bytes == *disc);
}

/// Breaks when a bad value or link takes the whole map down, reaches the
/// game, or is left out with no word about the tag and the field.
#[test]
fn a_change_that_cannot_be_leaves_the_disc_map_and_says_why() {
    let disc = Arc::new(disc_map());
    for (name, tag, lines, words) in [
        (
            "word",
            "bipd:invented\\person",
            "  set:\n    - {path: jump_velocity, value: high}\n",
            ["jump_velocity", "a number"],
        ),
        (
            "other",
            "weap:invented\\gun",
            "  set:\n    - {path: player_melee_damage, value: 'bipd:invented\\person'}\n",
            ["player_melee_damage", "another group"],
        ),
        (
            "row",
            "vehi:invented\\car",
            "  set:\n    - {path: 'seats[7].turnover_time', value: 1.0}\n",
            ["seats[7].turnover_time", "no such element"],
        ),
        (
            "moved",
            "bipd:invented\\person",
            "  set:\n    - {path: jump_velocity, from: 99.0, value: 1.0}\n",
            ["jump_velocity", "99"],
        ),
    ] {
        let data = Data::new(name);
        data.save(&[(tag, lines)]);
        let (map, record) = start(&disc, &data.0);
        assert!(map.bytes == *disc, "{name}: the disc's map is served");
        let said = format!("{:?} {:?}", record.error, record.refused);
        for word in words {
            assert!(said.contains(word), "{name}: {word:?} is not in {said}");
        }
    }
}

/// A 2 by 2 picture as a PNG.
fn png(rgba: &[u8; 16]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 2);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(rgba).unwrap();
    writer.finish().unwrap();
    out
}

/// Breaks when a new tag, a new picture or new words do not reach the game,
/// a changed tag cannot point to the new one, or the words beside the
/// changed ones are lost.
#[test]
fn a_new_tag_a_new_picture_and_new_words_are_what_the_game_reads() {
    let disc = Arc::new(disc_map());
    let data = Data::new("new");
    let rgba: [u8; 16] = std::array::from_fn(|i| 10 * i as u8 + 5);
    let picture = png(&rgba);
    let gun = "weap:invented\\gun";
    let link = "- tag: 'weap:invented\\gun'\n  set:\n    - {path: player_melee_damage, value: 'jpt!:mine\\slap'}\n";
    let words = format!("strings:\n  - {{id: \"{HELLO:#010x}\", language: en, text: \"Good evening, all of you\"}}\n");
    // Interface art is kept whole and at one size, so its pixels can be told.
    data.save_items(&[
        ("tag", "tags/slap.jpt!.yaml", Some("mine\\slap"), b"fields:\n  damage_lower_bound: 33.0\n"),
        ("bitmap", "pictures/face.png", Some("mine\\ui\\face"), &picture),
        ("edits", "edits/gun.yaml", Some(gun), link.as_bytes()),
        ("strings", "strings/tiny.yaml", None, words.as_bytes()),
    ]);
    let (mut m, record) = start(&disc, &data.0);
    assert!(record.refused.is_empty() && record.error.is_none(), "{record:?}");
    assert_eq!(record.added, 2);

    let hit = m.sim::<game::Weap>(gun).player_melee_damage.datum;
    assert_eq!(hit, m.id("jpt!:mine\\slap").0);
    let at = m.locate(hit as u16).unwrap().expect("the new tag has a place").address;
    assert_eq!(game::Jpt::decode(&m, at).unwrap().damage_lower_bound, 33.0);

    let face = "bitm:mine\\ui\\face";
    let image = [(0x44, 0, 0x74)];
    assert_eq!(m.at(face, &image, 4), 2 | 2 << 16, "two by two");
    let from = (m.at(face, &image, 0x1c) & 0x3fff_ffff) as usize;
    let pixels = tags::rgba_bitmap::argb8888_linear(2, 2, &rgba).unwrap();
    assert!(m.bytes[from..].starts_with(&pixels), "the picture's own pixels are where it points");

    let said = Localization::read(&mut m.map).unwrap();
    let say = |id| said.first_text(StringId(id), Language::English);
    assert_eq!(say(HELLO).as_deref(), Some("Good evening, all of you"));
    assert_eq!(say(BYE).as_deref(), Some("Bye"));
}

/// The fields the Game values page shows, by the tag that keeps each.
fn game_values() -> BTreeMap<Home, BTreeSet<String>> {
    let mut fields: BTreeMap<Home, BTreeSet<String>> = BTreeMap::new();
    let mut add = |home, path: String| {
        fields.entry(home).or_default().insert(path);
    };
    for area in game_values::areas::all() {
        for group in area.groups {
            group.rows.iter().for_each(|r| add(group.home, r.path.to_owned()));
        }
        for list in area.lists {
            list.rows.iter().for_each(|r| add(list.home, format!("{}[0].{}", list.path, r.path)));
        }
    }
    for row in game_values::difficulty::rows() {
        (0..4).for_each(|n| add(Home::Globals, row.path(n)));
    }
    fields
}

/// Where a field is, from its tag: the lists on the way, its offset, and
/// what it holds.
fn place(group: FourCC, path: &str) -> (Vec<(u32, u32, u32)>, u32, Kind) {
    let mut layout = Registry::builtin().group(group).expect("a known kind");
    let mut way = Vec::new();
    for step in path.split('.') {
        let name = step.split('[').next().unwrap();
        let field = layout.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("{path}: no {name}"));
        match &field.kind {
            Kind::Block(child) if step.ends_with(']') => {
                way.push((field.offset, 0, child.size));
                layout = child;
            }
            kind => return (way, field.offset, kind.clone()),
        }
    }
    panic!("{path} is a list")
}

/// Breaks when a number of the Game values page is written to another
/// field's place, or not at all: each is given a number of its own, all in
/// one package, and each is read back where the game keeps it.
#[test]
fn every_number_of_the_game_values_page_reaches_its_own_place() {
    let fields = game_values();
    let path = |home: Home| if home == Home::Globals { "globals\\globals" } else { "invented\\values" };
    let mut set = TagSet::new(CacheType::Multiplayer, "tiny", "invented\\scenarios\\tiny");
    let mut edits = Vec::new();
    let mut wanted: Vec<(String, String, Vec<(u32, u32, u32)>, u32, u32)> = Vec::new();
    let mut n = 0;
    for (home, paths) in &fields {
        let group = FourCC(home.group());
        let tag = format!("{group}:{}", path(*home));
        // One element of each list on the way to a value, the outer first.
        let mut lists: Vec<&str> = Vec::new();
        for p in paths {
            for (at, _) in p.match_indices("[0].") {
                if !lists.contains(&&p[..at]) {
                    lists.push(&p[..at]);
                }
            }
        }
        let def = Defs::builtin().group(group).unwrap();
        let block = to_built(def, &record(def, &lists, &[]), &mut |_| None).unwrap();
        set.add_group(group, None, None);
        let id = set.add_tag(group, path(*home), TagPayload::Built(block)).unwrap();
        if *home == Home::Globals {
            set.globals = id;
        }
        let mut lines = String::from("  set:\n");
        for p in paths {
            let (way, offset, kind) = place(group, p);
            let mut keep = |i: u32, bits| wanted.push((tag.clone(), p.clone(), way.clone(), offset + 4 * i, bits));
            match kind {
                Kind::Float { count, .. } => {
                    let values: Vec<f32> = (0..count).map(|i| (n + i) as f32 + 0.5).collect();
                    n += count;
                    values.iter().enumerate().for_each(|(i, v)| keep(i as u32, v.to_bits()));
                    if let [one] = values[..] {
                        lines += &format!("    - {{path: '{p}', value: {one:?}}}\n");
                    } else {
                        lines += &format!("    - {{path: '{p}', value: {values:?}}}\n");
                    }
                }
                Kind::Int { bytes: 4, count: 1, .. } => {
                    n += 1;
                    keep(0, n);
                    lines += &format!("    - {{path: '{p}', value: {n}}}\n");
                }
                // A link, a choice, a switch or a small whole number: the
                // test of each common kind has those.
                _ => {}
            }
        }
        edits.push((tag, lines));
    }
    assert!(wanted.len() > 60, "{} numbers", wanted.len());

    let disc = Arc::new(set.build().unwrap().0);
    let data = Data::new("values");
    let edits: Vec<(&str, &str)> = edits.iter().map(|(t, l)| (t.as_str(), l.as_str())).collect();
    data.save(&edits);
    let (m, record) = start(&disc, &data.0);
    assert!(record.refused.is_empty() && record.error.is_none(), "{record:?}");
    for (tag, field, way, offset, bits) in &wanted {
        assert_eq!(m.at(tag, way, *offset), *bits, "{tag} {field}");
    }
}
