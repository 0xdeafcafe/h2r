//! The loaded map's `clds` and `wrld` tags as its cloud layer and its world
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! The map's cloud layer is its `clds` tag and its world its `wrld` tag,
//! each at most one (a package adds them at `sky\clouds` and `sky\world`).
//! [`install`] finds both in the guest's tag index at a map load
//! (`game_render::sky_tags::ensure`, from the native world's BSP load) and
//! puts them in force: the layer with `sky_clouds::set` and its painted
//! layers with `sky_clouds::set_painted`, the world with
//! `native_render::day_cycle::set_world`. A map with no `clds` tag has no
//! clouds from a tag (a converted store level's own layer may stand in,
//! `game_render::sky_tags`); one with no `wrld` tag takes its store level's
//! own world (`world.yaml`) when it has one, else is a planet whose noon
//! sun is the sky tag's.
//!
//! **Live.** An edit that writes either tag (Studio's field panel or Clouds
//! panel through `edit.set` / `edit.batch`) reaches [`written`] from the
//! hot-edit glue's tag notices (`hot_glue::tag_written`), the bytes already
//! in guest memory: the tag is read again and put in force, so the renderer
//! draws it at its next frame. A value the layer cannot run on keeps the
//! last good one in force and is reported. The session's `clouds.*`
//! overrides stay over whatever the tag holds (`sky_clouds::get`).
use std::sync::Mutex;

use sky_clouds::SkyClouds;
use sky_light::world::SkyWorld;

/// The tag index's group words: the four characters, big-endian.
pub const CLDS: u32 = u32::from_be_bytes(sky_clouds::tag::GROUP);
pub const WRLD: u32 = u32::from_be_bytes(sky_light::world::tag::GROUP);

/// The tag index header's slot count, and the entry table's entry size
/// (`hot_tags::index`).
const HEADER_COUNT: u32 = 0x18;
const ENTRY_SIZE: u32 = 16;
/// The most slots an index holds.
const MAX_SLOTS: u32 = 0x1_0000;

/// Reads guest bytes at an address; false for memory that does not read.
pub type Read<'a> = &'a dyn Fn(u32, &mut [u8]) -> bool;

/// One tag of the index: its datum, its metadata's address and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    pub datum: u32,
    pub address: u32,
    pub size: u32,
}

/// The map's cloud tag as read.
#[derive(Clone, Debug, PartialEq)]
pub struct Clouds {
    pub tag: Entry,
    pub layer: SkyClouds,
    /// The `shad` datums its painted block names (null ones left out).
    pub painted: Vec<u32>,
}

/// What one read of the index found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub clouds: Option<Clouds>,
    pub world: Option<(Entry, SkyWorld)>,
    /// What did not read: a tag whose values the layer cannot run on, a
    /// second tag of a group.
    pub problems: Vec<String>,
}

fn word(read: Read<'_>, at: u32) -> Option<u32> {
    let mut b = [0u8; 4];
    read(at, &mut b).then(|| u32::from_le_bytes(b))
}

/// The first tag of each group in the guest's index (`index`: the
/// address of the index header, `entries`: of its entry table), or why
/// there is no index.
pub fn entries_of(read: Read<'_>, index: u32, entries: u32) -> Result<(Option<Entry>, Option<Entry>, Vec<String>), String> {
    if index == 0 || entries == 0 {
        return Err("no tag index: no map is loaded".into());
    }
    let count = word(read, index + HEADER_COUNT).ok_or("the tag index header does not read")?;
    if count > MAX_SLOTS {
        return Err(format!("the tag index has {count} slots: not an index"));
    }
    let (mut clouds, mut world, mut problems) = (None, None, Vec::new());
    for slot in 0..count {
        let mut b = [0u8; 16];
        if !read(entries + slot * ENTRY_SIZE, &mut b) {
            return Err(format!("tag entry {slot} does not read"));
        }
        let w = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().expect("four bytes"));
        let (group, datum, address, size) = (w(0), w(4), w(8), w(12));
        if datum == u32::MAX || address == 0 || (group != CLDS && group != WRLD) {
            continue;
        }
        let entry = Entry { datum, address, size };
        let (held, name) = if group == CLDS { (&mut clouds, "clds") } else { (&mut world, "wrld") };
        match held {
            None => *held = Some(entry),
            Some(first) => problems.push(format!(
                "a second {name} tag {datum:#010x}: the first, {:#010x}, is the map's",
                first.datum
            )),
        }
    }
    Ok((clouds, world, problems))
}

/// The `clds` tag at `tag`: its layer, checked, and its painted layers'
/// shader datums.
pub fn read_clouds(read: Read<'_>, tag: Entry) -> Result<Clouds, String> {
    use sky_clouds::tag::{MIN_SIZE, PAINTED_ELEMENT, SIZE, painted_block, read_root};
    if (tag.size as usize) < MIN_SIZE {
        return Err(format!("clds {:#010x} is {:#x} bytes, not {SIZE:#x}", tag.datum, tag.size));
    }
    // A tag built before the root's last fields reads them at their
    // defaults (`read_root`).
    let mut root = vec![0u8; (tag.size as usize).min(SIZE)];
    if !read(tag.address, &mut root) {
        return Err(format!("clds {:#010x} does not read", tag.datum));
    }
    let layer = read_root(&root).map_err(|e| format!("clds {:#010x}: {e}", tag.datum))?;
    let (count, address) = painted_block(&root).unwrap_or_default();
    if count > 64 {
        return Err(format!("clds {:#010x}: {count} painted layers", tag.datum));
    }
    let mut painted = Vec::new();
    for i in 0..count {
        // Each element is a `shad` reference: the group word, then the datum.
        let datum = word(read, address + i * PAINTED_ELEMENT as u32 + 4)
            .ok_or_else(|| format!("clds {:#010x}: painted layer {i} does not read", tag.datum))?;
        if datum != u32::MAX {
            painted.push(datum);
        }
    }
    Ok(Clouds { tag, layer, painted })
}

/// The `wrld` tag at `tag`, checked.
pub fn read_world(read: Read<'_>, tag: Entry) -> Result<SkyWorld, String> {
    use sky_light::world::tag::{SIZE, read_root};
    if (tag.size as usize) < SIZE {
        return Err(format!("wrld {:#010x} is {:#x} bytes, not {SIZE:#x}", tag.datum, tag.size));
    }
    let mut root = vec![0u8; SIZE];
    if !read(tag.address, &mut root) {
        return Err(format!("wrld {:#010x} does not read", tag.datum));
    }
    read_root(&root).map_err(|e| format!("wrld {:#010x}: {e}", tag.datum))
}

/// Both tags of the loaded map, read from the guest's index
/// (`TAG_INDEX`, `TAG_ENTRIES`).
pub fn find(read: Read<'_>) -> Result<Found, String> {
    let index = word(read, guest_layout::points::TAG_INDEX.base).ok_or("the tag index pointer does not read")?;
    let entries = word(read, guest_layout::points::TAG_ENTRIES.base).ok_or("the tag entry pointer does not read")?;
    let (clouds, world, mut problems) = entries_of(read, index, entries)?;
    let clouds = clouds.and_then(|t| read_clouds(read, t).map_err(|e| problems.push(e)).ok());
    let world = world.and_then(|t| read_world(read, t).map(|w| (t, w)).map_err(|e| problems.push(e)).ok());
    Ok(Found { clouds, world, problems })
}

/// What is in force from the map's tags, for `render.clouds`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InForce {
    /// The `clds` tag in force (its datum), when the map has one that read.
    pub clouds: Option<u32>,
    pub painted: Vec<u32>,
    /// The `wrld` tag in force and its world.
    pub world: Option<(u32, SkyWorld)>,
    /// The world of the map's store level (its `world.yaml`), in force when
    /// the map has no `wrld` tag that read.
    pub level_world: Option<SkyWorld>,
    /// What did not read, at the load or at a live edit since.
    pub problems: Vec<String>,
    /// Live edits of either tag put in force since the load.
    pub live_edits: u32,
}

static IN_FORCE: Mutex<Option<InForce>> = Mutex::new(None);

/// What [`install`] and [`written`] put in force.
pub fn in_force() -> InForce {
    IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_default()
}

fn put_world(world: Option<SkyWorld>) {
    #[cfg(feature = "gpu")]
    native_render::day_cycle::set_world(world.as_ref().map(world_of));
    #[cfg(not(feature = "gpu"))]
    let _ = world;
}

/// Puts `found` in force: its layer and painted layers (none: no clouds
/// from a tag, `fallback` in their place when given) and its world (none:
/// `level_world`, the store level's own, when given, else the default
/// planet). Logs once what did not read.
pub fn install(map: &str, found: &Found, fallback: Option<(SkyClouds, Vec<u32>)>, level_world: Option<SkyWorld>) {
    for problem in &found.problems {
        logging::gap!((), "sky tags: {map}: {problem}");
    }
    match (&found.clouds, fallback) {
        (Some(c), _) => {
            sky_clouds::set(Some(c.layer));
            sky_clouds::set_painted(c.painted.clone());
        }
        (None, Some((layer, painted))) => {
            sky_clouds::set(Some(layer));
            sky_clouds::set_painted(painted);
        }
        (None, None) => {
            sky_clouds::set(None);
            sky_clouds::set_painted(Vec::new());
        }
    }
    let level_world = level_world.filter(|_| found.world.is_none());
    put_world(found.world.map(|(_, w)| w).or(level_world));
    *IN_FORCE.lock().unwrap_or_else(|e| e.into_inner()) = Some(InForce {
        clouds: found.clouds.as_ref().map(|c| c.tag.datum),
        painted: found.clouds.as_ref().map(|c| c.painted.clone()).unwrap_or_default(),
        world: found.world.map(|(t, w)| (t.datum, w)),
        level_world,
        problems: found.problems.clone(),
        live_edits: 0,
    });
}

/// A live edit wrote tag `datum` of `group` (at `address`, `size` bytes):
/// a `clds` or `wrld` tag is read again and put in force. The map's tag of
/// the group is the one written (a map has one); a value the layer or the
/// world cannot run on keeps the last good one and is reported. Other
/// groups do nothing.
pub fn written(read: Read<'_>, group: u32, datum: u32, address: u32, size: u32) {
    let tag = Entry { datum, address, size };
    let mut state = IN_FORCE.lock().unwrap_or_else(|e| e.into_inner());
    let state = state.get_or_insert_with(InForce::default);
    match group {
        CLDS => match read_clouds(read, tag) {
            Ok(c) => {
                sky_clouds::set(Some(c.layer));
                sky_clouds::set_painted(c.painted.clone());
                state.clouds = Some(datum);
                state.painted = c.painted;
                state.live_edits += 1;
            }
            Err(e) => {
                logging::warn!(target: "clouds", "a live edit of the cloud tag keeps the last layer: {e}");
                state.problems.push(e);
            }
        },
        WRLD => match read_world(read, tag) {
            Ok(w) => {
                put_world(Some(w));
                state.world = Some((datum, w));
                state.live_edits += 1;
            }
            Err(e) => {
                logging::warn!(target: "clouds", "a live edit of the world tag keeps the last world: {e}");
                state.problems.push(e);
            }
        },
        _ => {}
    }
}

/// The renderer's world for a `wrld` tag (`native_render::day_cycle::World`):
/// a value left out is the kind's default or the sky tag's sun's.
#[cfg(feature = "gpu")]
pub fn world_of(s: &SkyWorld) -> native_render::day_cycle::World {
    use native_render::day_cycle::{Kind as K, World};
    let kind = match s.kind {
        sky_light::world::WorldKind::Planet => K::Planet,
        sky_light::world::WorldKind::Ring => K::Ring,
        sky_light::world::WorldKind::Fixed => K::Fixed,
    };
    let d = World::of_kind(kind);
    World {
        kind,
        latitude: s.latitude,
        tilt: s.tilt.or(d.tilt),
        day: s.day.unwrap_or(d.day),
        day_length_hours: s.day_length_hours.unwrap_or(d.day_length_hours),
        axis: s.axis,
        ring_shadow: s.ring_shadow,
        ring_width: s.ring_width.unwrap_or(d.ring_width),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sky_light::world::WorldKind;
    use std::collections::BTreeMap;

    /// Guest memory as a few spans.
    struct Mem(BTreeMap<u32, Vec<u8>>);

    impl Mem {
        fn read(&self, at: u32, out: &mut [u8]) -> bool {
            for (&base, bytes) in &self.0 {
                let end = base as usize + bytes.len();
                if at >= base && at as usize + out.len() <= end {
                    let from = (at - base) as usize;
                    out.copy_from_slice(&bytes[from..from + out.len()]);
                    return true;
                }
            }
            false
        }
    }

    const INDEX: u32 = 0x1000;
    const ENTRIES: u32 = 0x2000;

    /// An index of `tags` (group, datum, address, size) with their roots.
    fn map(tags: &[(u32, u32, u32, Vec<u8>)]) -> Mem {
        let mut m = BTreeMap::new();
        let mut header = vec![0u8; 0x20];
        header[0x18..0x1c].copy_from_slice(&(tags.len() as u32).to_le_bytes());
        m.insert(INDEX, header);
        let mut table = Vec::new();
        for (group, datum, address, root) in tags {
            for w in [*group, *datum, *address, root.len() as u32] {
                table.extend_from_slice(&w.to_le_bytes());
            }
            m.insert(*address, root.clone());
        }
        m.insert(ENTRIES, table);
        Mem(m)
    }

    fn found(m: &Mem) -> Found {
        let read = |a: u32, b: &mut [u8]| m.read(a, b);
        let (c, w, mut problems) = entries_of(&read, INDEX, ENTRIES).unwrap();
        let clouds = c.and_then(|t| read_clouds(&read, t).map_err(|e| problems.push(e)).ok());
        let world = w.and_then(|t| read_world(&read, t).map(|x| (t, x)).map_err(|e| problems.push(e)).ok());
        Found { clouds, world, problems }
    }

    /// A map with no `clds` tag has no layer from a tag (no clouds, unless
    /// a converted level's own stands in), and none with no `wrld` tag.
    #[test]
    fn a_map_without_the_tags_has_neither() {
        let shad = u32::from_be_bytes(*b"shad");
        let m = map(&[(shad, 0xe000_0001, 0x5000, vec![0; 0x54])]);
        assert_eq!(found(&m), Found::default());
    }

    /// The map's `clds` and `wrld` tags read back as written, the painted
    /// block's shader datums with them; a second tag of a group is named.
    #[test]
    fn the_maps_tags_read_with_their_painted_layers() {
        let layer = SkyClouds { coverage: 0.4, full_res: true, ..SkyClouds::default() };
        let mut root = sky_clouds::tag::write_root(&layer);
        let block = sky_clouds::tag::PAINTED_BLOCK;
        root[block..block + 4].copy_from_slice(&2u32.to_le_bytes());
        root[block + 4..block + 8].copy_from_slice(&0x7000u32.to_le_bytes());
        let mut painted = Vec::new();
        for datum in [0xe1a4_0010u32, u32::MAX] {
            painted.extend_from_slice(&u32::from_be_bytes(*b"shad").to_le_bytes());
            painted.extend_from_slice(&datum.to_le_bytes());
        }
        let world = SkyWorld { latitude: Some(-4.0), ..SkyWorld::of(WorldKind::Planet) };
        let mut m = map(&[
            (CLDS, 0xe100_0002, 0x5000, root.clone()),
            (WRLD, 0xe100_0003, 0x6000, sky_light::world::tag::write_root(&world)),
            (CLDS, 0xe100_0004, 0x8000, root),
        ]);
        m.0.insert(0x7000, painted);
        let f = found(&m);
        let c = f.clouds.unwrap();
        assert_eq!((c.layer, c.painted, c.tag.datum), (layer, vec![0xe1a4_0010], 0xe100_0002), "the null reference is left out");
        assert_eq!(f.world, Some((Entry { datum: 0xe100_0003, address: 0x6000, size: 0x20 }, world)));
        assert_eq!(f.problems.len(), 1);
        assert!(f.problems[0].contains("second clds"), "{:?}", f.problems);
    }

    /// A tag whose values the layer cannot run on is reported, not drawn.
    #[test]
    fn a_bad_tag_is_reported() {
        let mut root = sky_clouds::tag::write_root(&SkyClouds::default());
        root[0..4].copy_from_slice(&3.0f32.to_le_bytes());
        let m = map(&[(CLDS, 0xe100_0002, 0x5000, root)]);
        let f = found(&m);
        assert_eq!(f.clouds, None);
        assert!(f.problems[0].contains("coverage"), "{:?}", f.problems);
    }

    /// A live edit of the cloud tag puts the new layer in force; a bad one
    /// keeps the last; another group's write does nothing.
    #[test]
    fn a_live_edit_puts_the_tag_in_force() {
        let before = SkyClouds { coverage: 0.2, ..SkyClouds::default() };
        let after = SkyClouds { coverage: 0.6, ..SkyClouds::default() };
        let m = map(&[(CLDS, 0xe100_0002, 0x5000, sky_clouds::tag::write_root(&after))]);
        let read = |a: u32, b: &mut [u8]| m.read(a, b);
        sky_clouds::set(Some(before));
        written(&read, u32::from_be_bytes(*b"shad"), 0xe100_0002, 0x5000, 0x11c);
        assert_eq!(sky_clouds::loaded(), Some(before), "another group");
        written(&read, CLDS, 0xe100_0002, 0x5000, 0x11c);
        assert_eq!(sky_clouds::loaded(), Some(after));
        let mut bad = sky_clouds::tag::write_root(&after);
        bad[8..12].copy_from_slice(&(-1.0f32).to_le_bytes());
        let m = map(&[(CLDS, 0xe100_0002, 0x5000, bad)]);
        let read = |a: u32, b: &mut [u8]| m.read(a, b);
        written(&read, CLDS, 0xe100_0002, 0x5000, 0x11c);
        assert_eq!(sky_clouds::loaded(), Some(after), "a thickness below 0 keeps the last layer");
        assert!(in_force().problems.iter().any(|p| p.contains("thickness")));
        sky_clouds::set(None);
    }
}
