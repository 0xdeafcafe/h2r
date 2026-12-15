//! The view's object and light lists (`SCENE_CLUSTER_GATHER` `0x001320f0`'s
//! objects and lights): the guest's reads become `scene_extract`'s inputs
//! and its rows, clip masks, stamps and light list become the guest's
//! writes (docs/engine/native-render/world/native-visibility.md, "Objects"). The walk is
//! `scene_extract::visibility::object_rows`, the lights are
//! `scene_extract::lights::gather`; nothing here decides what is listed.

use scene_extract::GuestRead;
use scene_extract::lights::gather::{self as light_gather, GatherView, LightWorld};
use scene_extract::visibility::Decline;
use scene_extract::visibility::flood::Reached;
use scene_extract::visibility::frusta::{Frustum, WindowFrusta};
use scene_extract::visibility::guest::{self, CLUSTER_OBJECTS};
use scene_extract::visibility::object_rows::{self, ObjectRows, RowObject, RowView, RowWorld};
use scene_extract::visibility::objects::{Clip, ObjectInfo};

use super::lights::{LIGHT_BYTES, LIGHT_EPOCH, pool as light_pool};
use super::objects::{
    ACTIVE_BSP, LIGHT_VIS, List, MAIN_VIS, Row, SMALL_SPHERE, VIEW_KIND, VIS_FLAGS, cluster_uses_sky,
};
use super::*;
use sim_objects::marks;

/// The object visit marks' generation and retail's stamps; the walk reads
/// and writes the installed marks (`sim_objects::marks`).
#[cfg(test)]
const OBJECT_EPOCH: u32 = marks::Marks::RETAIL.generation;
#[cfg(test)]
const OBJECT_STAMPS: u32 = marks::Marks::RETAIL.base;
const CLUSTER_LIMIT: u16 = 512;
/// Offsets in the visibility struct and its cluster records.
const MODE: u32 = 0x2a7c;
const SPHERE_CENTRE: u32 = 0x2a68;
const SPHERE_RADIUS: u32 = 0x2a74;
const PLANE_NORMAL: u32 = 0x2a88;
const PLANE_OFFSET: u32 = 0x2a94;
const PRIOR_VIS: u32 = 0x2ad0;
const OBJECT_LIST: u32 = 0x14;
const LIGHT_LIST: u32 = 0x10;
const START_CLUSTER: u32 = 8;
const MASKS_USED: u32 = 0xa5e;
const MASK_WORDS: u32 = 0xa60;
const REGION_COUNT: u32 = 0xa6c;
const REGIONS: u32 = 0xa6e;
const REGION_STRIDE: u32 = 0x1a;
const WINDOWS: u32 = 0x1974;
const WINDOW_STRIDE: u32 = 0x108;

struct Ro<'a>(&'a dyn GuestMemory);

impl GuestRead for Ro<'_> {
    fn read_u32(&self, addr: u32) -> Option<u32> {
        self.0.u32(addr).ok()
    }
}

fn refusal(why: Decline) -> Refusal {
    match why {
        Decline::Unread(_) => Refusal::Memory,
        Decline::Mode => Refusal::Unsupported(UnsupportedRefusal::VisibilityMode),
        _ => Refusal::Layout,
    }
}

pub(super) fn gather(m: &dyn GuestMemory, cpu: &CpuAbi) -> (SceneList, Result<Output>) {
    let vis = stack(m, cpu, 4);
    let stage = if vis == Ok(LIGHT_VIS) {
        SceneList::LightObjects
    } else {
        SceneList::ViewObjects
    };
    (stage, vis.and_then(|vis| build(m, cpu, vis)))
}

fn build(m: &dyn GuestMemory, cpu: &CpuAbi, vis: u32) -> Result<Output> {
    fp_supported(cpu)?;
    let kind = m.u32(at(vis, VIEW_KIND)?)?;
    if !matches!((vis, kind), (MAIN_VIS, 0) | (LIGHT_VIS, 1 | 2)) {
        return Err(Refusal::Unsupported(UnsupportedRefusal::View { vis, kind }));
    }
    let mode = m.u32(at(vis, MODE)?)?;
    if mode > 2 {
        return Err(Refusal::Layout);
    }
    // The sphere mode's containment test is in the x87's double precision.
    if mode == 1 && cpu.x87.control != 0x027f {
        return Err(Refusal::Unsupported(UnsupportedRefusal::X87Control {
            control: u32::from(cpu.x87.control),
        }));
    }
    let clusters = ptr(m, vis)?;
    let count = m.u16(at(clusters, REGION_COUNT)?)?;
    if count > CLUSTER_LIMIT {
        return Err(Refusal::Layout);
    }
    let list = List::read(m, ptr(m, at(vis, OBJECT_LIST)?)?)?;
    // This entry follows the visibility reset and has no prior object rows.
    if list.count != 0 {
        return Err(Refusal::Unsupported(UnsupportedRefusal::PriorRows {
            list: "object",
            count: list.count as u32,
        }));
    }
    let view_flags = m.u32(at(vis, VIS_FLAGS)?)?;
    let prior = m.u32(at(vis, PRIOR_VIS)?)?;
    let restrict_to = if prior != 0 && view_flags & 1 != 0 {
        let prior = List::read(m, ptr(m, at(prior, OBJECT_LIST)?)?)?;
        Some(prior.rows(m)?.into_iter().map(|row| row.handle).collect())
    } else {
        None
    };
    let mut ids = Vec::with_capacity(usize::from(count));
    for ordinal in 0..u32::from(count) {
        let cluster = m.u16(at(clusters, REGIONS + ordinal * REGION_STRIDE)?)?;
        if cluster >= CLUSTER_LIMIT {
            return Err(Refusal::Layout);
        }
        ids.push(cluster);
    }
    let reached = Reached {
        clusters: ids,
        ..Reached::default()
    };
    let main_view = kind == 0;
    let want_objects = view_flags & 0x40 == 0 && count != 0;
    let want_lights = main_view && view_flags & 0x10 == 0;
    let clip = read_clip(m, vis, mode, clusters, &reached, want_objects || want_lights)?;

    let mut out = Output::default();
    if want_lights {
        publish_lights(m, vis, view_flags, &reached, &clip, &mut out)?;
    }
    let world = if want_objects {
        read_world(m, main_view, &reached.clusters)?
    } else {
        RowWorld::default()
    };
    let rows = object_rows::object_rows(&world, &row_view(m, vis, main_view, mode, view_flags, &list, restrict_to)?, &reached, &clip)
        .map_err(refusal)?;
    publish_objects(m, vis, &list, rows, &mut out)?;
    Ok(out)
}

/// The view's clip: the sphere, nothing, or the windows of each region's
/// cluster, read only when something is tested against them.
fn read_clip(
    m: &dyn GuestMemory,
    vis: u32,
    mode: u32,
    clusters: u32,
    reached: &Reached,
    tested: bool,
) -> Result<Clip> {
    Ok(match mode {
        0 if tested => Clip::Frusta(portal_windows(m, clusters, &reached.clusters)?),
        0 => Clip::Frusta(WindowFrusta::default()),
        1 => Clip::Sphere {
            centre: m.vec3(at(vis, SPHERE_CENTRE)?)?,
            radius: m.f32(at(vis, SPHERE_RADIUS)?)?,
        },
        _ => Clip::All,
    })
}

/// Each region's windows (`0x00165010`'s groups of up to six), with the
/// region's cluster.
fn portal_windows(m: &dyn GuestMemory, clusters: u32, ids: &[u16]) -> Result<WindowFrusta> {
    let groups = u32::from(m.u16(clusters)?);
    if groups > 6 {
        return Err(Refusal::Layout);
    }
    let mut windows = Vec::new();
    for (ordinal, &cluster) in ids.iter().enumerate() {
        let region = at(clusters, REGIONS + ordinal as u32 * REGION_STRIDE)?;
        for group in 0..groups {
            let count = u32::from(m.u16(at(region, 2 + group * 2)?)?);
            if count == 0 {
                continue;
            }
            let first = u32::from(m.u16(at(region, 0xe + group * 2)?)?);
            if first + count > 0x8000 {
                return Err(Refusal::Layout);
            }
            for window in first..first + count {
                windows.push((cluster, read_window(m, at(clusters, WINDOWS + window * WINDOW_STRIDE)?)?));
            }
        }
    }
    Ok(WindowFrusta(windows))
}

/// A window's box (`+0x60`) and six planes (`+0x78`), contiguous.
fn read_window(m: &dyn GuestMemory, window: u32) -> Result<Frustum> {
    let mut bytes = [0; 0x78];
    m.read(at(window, 0x60)?, &mut bytes)?;
    let f32_at = |offset: usize| f32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    Ok(Frustum {
        bounds: std::array::from_fn(|i| f32_at(4 * i)),
        planes: std::array::from_fn(|p| std::array::from_fn(|k| f32_at(0x18 + 16 * p + 4 * k))),
    })
}

fn row_view(
    m: &dyn GuestMemory,
    vis: u32,
    main_view: bool,
    mode: u32,
    flags: u32,
    list: &List,
    restrict_to: Option<Vec<u32>>,
) -> Result<RowView> {
    let masks_used = m.u16(at(vis, MASKS_USED)?)?;
    let mut mask_zero = [0; 4];
    for (i, word) in mask_zero.iter_mut().enumerate() {
        *word = m.u32(at(vis, MASK_WORDS + 4 * i as u32)?)?;
    }
    Ok(RowView {
        main_view,
        flags,
        capacity: list.capacity,
        // Only a portal-clipped main view's objects are tested against it.
        small_sphere: if mode == 0 { m.f32(SMALL_SPHERE)? } else { 0.0 },
        plane: if flags & 0x200 != 0 {
            Some((m.vec3(at(vis, PLANE_NORMAL)?)?, m.f32(at(vis, PLANE_OFFSET)?)?))
        } else {
            None
        },
        masks_used,
        mask_zero,
        restrict_to,
    })
}

/// The object references of the clusters (and the sky cluster, in the main
/// view), the objects they name and which of those the guest stamped.
fn read_world(m: &dyn GuestMemory, main_view: bool, clusters: &[u16]) -> Result<RowWorld> {
    let read = Ro(m);
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let marks = marks::current();
    let epoch = m.u32(marks.generation)?;
    let mut world = RowWorld::default();
    for &cluster in clusters {
        if cluster_uses_sky(m, u32::from(cluster))? {
            world.sky_clusters.insert(cluster);
        }
    }
    if main_view {
        world.sky = sky_cluster(m, &read, clusters.len())?;
    }
    for &cluster in clusters.iter().chain(world.sky.as_ref()) {
        if world.refs.contains_key(&cluster) {
            continue;
        }
        let lists = [
            guest::references(&read, CLUSTER_OBJECTS[0], cluster).map_err(refusal)?,
            guest::references(&read, CLUSTER_OBJECTS[1], cluster).map_err(refusal)?,
        ];
        for &handle in lists.iter().flatten() {
            if world.objects.contains_key(&handle) {
                continue;
            }
            world.objects.insert(handle, read_object(m, objects, handle, !main_view)?);
            if let Some(stamp) = marks.at(handle)
                && m.u32(stamp)? == epoch
            {
                world.stamped.insert(handle & 0xffff);
            }
        }
        world.refs.insert(cluster, lists);
    }
    Ok(world)
}

/// The cluster whose objects the main view adds unclipped.
fn sky_cluster(m: &dyn GuestMemory, read: &Ro, count: usize) -> Result<Option<u16>> {
    if count == 0 {
        return Ok(None);
    }
    let sky = guest::sky_cluster(read, m.u32(ACTIVE_BSP)?).map_err(refusal)?;
    if sky.is_some_and(|cluster| cluster >= CLUSTER_LIMIT) {
        return Err(Refusal::Layout);
    }
    Ok(sky)
}

/// One object's sphere (the first, or a light view's second), type and the
/// two body bits the rows read.
fn read_object(m: &dyn GuestMemory, objects: Pool, handle: u32, light: bool) -> Result<RowObject> {
    let body = objects.body(m, handle)?;
    let sphere = at(body, if light { 0x50 } else { 0x30 })?;
    Ok(RowObject {
        info: ObjectInfo {
            centre: m.vec3(sphere)?,
            radius: m.f32(at(sphere, 12)?)?,
            kind: m.u8(at(body, 0xaa)?)?,
        },
        one_sided: m.u8(at(body, 6)?)? & 1 != 0,
        clip_mask: m.u8(at(body, 7)?)? & 0x80 != 0,
    })
}

fn publish_objects(m: &dyn GuestMemory, vis: u32, list: &List, rows: ObjectRows, out: &mut Output) -> Result<()> {
    let published: Vec<Row> = rows
        .rows
        .iter()
        .map(|row| {
            let mut published = Row::plain(row.handle);
            published.flags = row.flags;
            published.mask = row.mask;
            published
        })
        .collect();
    list.publish(m, out, &published)?;
    let marks = marks::current();
    let epoch = m.u32(marks.generation)?;
    for index in rows.stamps {
        out.word(marks.at(index).ok_or(Refusal::Layout)?, epoch);
    }
    out.half(at(vis, MASKS_USED)?, rows.masks_used);
    for ((mask, word), value) in rows.mask_words {
        out.word(at(vis, MASK_WORDS + u32::from(mask) * 16 + u32::from(word) * 4)?, value);
    }
    Ok(())
}

/// The main view's visible lights: the list at `+0x10` and each listed
/// light's stamp.
fn publish_lights(
    m: &dyn GuestMemory,
    vis: u32,
    view_flags: u32,
    reached: &Reached,
    clip: &Clip,
    out: &mut Output,
) -> Result<()> {
    let list = List::read(m, ptr(m, at(vis, LIGHT_LIST)?)?)?;
    if list.count != 0 {
        return Err(Refusal::Unsupported(UnsupportedRefusal::PriorRows {
            list: "light",
            count: list.count as u32,
        }));
    }
    let lights = light_pool(m)?;
    let epoch = m.u32(LIGHT_EPOCH)?;
    let start = m.u16(at(vis, START_CLUSTER)?)?;
    let mut world = if reached.clusters.is_empty() && start == u16::MAX {
        LightWorld::default()
    } else {
        light_gather::read_world(m, &reached.clusters).ok_or(Refusal::Layout)?
    };
    for &handle in world.lights.keys() {
        let record = lights.slot(m, handle)?;
        if m.u32(at(record, 0xc)?)? == epoch {
            world.stamped.insert(handle & 0xffff);
        }
    }
    let view = GatherView {
        flags: view_flags,
        start,
        capacity: list.capacity,
    };
    let handles = light_gather::gather(&world, &view, reached, clip);
    let rows: Vec<Row> = handles.iter().map(|&handle| Row::plain(handle)).collect();
    list.publish(m, out, &rows)?;
    for handle in handles {
        let record = at(lights.data, (handle & 0xffff) * LIGHT_BYTES)?;
        out.word(at(record, 0xc)?, epoch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const CLUSTERS: u32 = 0x10000;
    const LIST: u32 = 0x20000;
    const HANDLES: u32 = 0x21000;
    const FLAGS: u32 = 0x22000;
    const EXTRAS: u32 = 0x23000;
    const MASKS: u32 = 0x24000;
    const OBJ_POOL: u32 = 0x30000;
    const OBJ_DATA: u32 = 0x31000;
    const BODIES: u32 = 0x32000;
    const CHAIN_HEADS: u32 = 0x40000;
    const REF_POOL: u32 = 0x41000;
    const REF_DATA: u32 = 0x42000;
    const STACK: u32 = 0x50000;
    const EPOCH: u32 = 17;

    fn handle(i: u32) -> u32 {
        0x10000 | i
    }

    fn row(handle: u32, flags: u16, mask: u16) -> Row {
        let mut row = Row::plain(handle);
        row.flags = flags;
        row.mask = mask;
        row
    }

    /// A light view of two clusters and three objects (at x of 0, 3.4 and 8;
    /// the second one-sided, and with a clip mask when `masked`) under a
    /// view sphere of radius 3. Cluster 0 lists the first object, then the
    /// second and third; cluster 1 the second and third, then none.
    fn guest(masked: bool) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(LIGHT_VIS, CLUSTERS)
            .put_u32(LIGHT_VIS + VIEW_KIND, 1)
            .put_u32(LIGHT_VIS + MODE, 1)
            .put_f32(LIGHT_VIS + SPHERE_RADIUS, 3.0)
            .put_u32(LIGHT_VIS + OBJECT_LIST, LIST)
            .put_u16(LIGHT_VIS + MASKS_USED, 0)
            .put_u16(CLUSTERS + REGION_COUNT, 2)
            .put_u16(CLUSTERS + REGIONS, 0)
            .put_u16(CLUSTERS + REGIONS + REGION_STRIDE, 1)
            .put_u32(ACTIVE_BSP, 0)
            .put_u32(LIST, 10)
            .put_u32(LIST + 8, FLAGS)
            .put_u32(LIST + 0xc, HANDLES)
            .put_u32(LIST + 0x10, EXTRAS)
            .put_u32(LIST + 0x14, MASKS)
            .put_u32(OBJECTS, OBJ_POOL)
            .put_u32(OBJ_POOL + 0x24, 12)
            .put_u32(OBJ_POOL + 0x38, 3)
            .put_u32(OBJ_POOL + 0x44, OBJ_DATA)
            .put_u32(OBJECT_EPOCH, EPOCH)
            .put_u32(OBJECT_STAMPS, 0)
            .put_u32(STACK + 4, LIGHT_VIS);
        for (i, x) in [0.0, 3.4, 8.0].into_iter().enumerate() {
            let i = i as u32;
            let body = BODIES + i * 0x100;
            m.put_u16(OBJ_DATA + i * 12, 1)
                .put_u32(OBJ_DATA + i * 12 + 8, body)
                .put_u8(body + 6, u8::from(i == 1))
                .put_u8(body + 7, if masked && i == 1 { 0x80 } else { 0 })
                .put_f32(body + 0x50, x)
                .put_f32(body + 0x5c, 0.5);
        }
        for (partition, (heads, header)) in CLUSTER_OBJECTS.into_iter().enumerate() {
            let i = partition as u32;
            let pool = REF_POOL + i * 0x80;
            m.put_u32(heads, CHAIN_HEADS + i * 8)
                .put_u32(header, pool)
                .put_u32(pool + 0x24, 12)
                .put_u32(pool + 0x38, 3)
                .put_u32(pool + 0x44, REF_DATA);
        }
        m.put_u32(CHAIN_HEADS, handle(0))
            .put_u32(CHAIN_HEADS + 4, handle(1))
            .put_u32(CHAIN_HEADS + 8, handle(1))
            .put_u32(CHAIN_HEADS + 12, NONE);
        for (i, next) in [(0, NONE), (1, handle(2)), (2, NONE)] {
            let node = REF_DATA + i * 12;
            m.put_u16(node, 1).put_u32(node + 4, handle(i)).put_u32(node + 8, next);
        }
        m
    }

    fn cpu() -> CpuAbi {
        CpuAbi {
            esp: STACK,
            ..CpuAbi::xbox_thread()
        }
    }

    /// The rows scene-extract makes, as the guest-reading gather this
    /// replaced wrote them: its rows, counts, stamps and clip masks.
    #[test]
    fn the_rows_the_masks_and_the_stamps_are_published_to_the_guests_lists() {
        for masked in [false, true] {
            let mut m = guest(masked);
            let (stage, out) = gather(&m, &cpu());
            assert!(matches!(stage, SceneList::LightObjects));
            let out = out.unwrap();
            assert_eq!(m.u16(LIST + 4).unwrap(), 0, "nothing is written before the output is published");
            for edit in out.writes {
                m.put(edit.addr, edit.bytes.slice());
            }
            assert_eq!(m.u16(LIST + 4).unwrap(), 2);
            let rows = List::read(&m, LIST).unwrap().rows(&m).unwrap();
            if masked {
                assert_eq!(rows, [row(handle(0), 0xf800, u16::MAX), row(handle(1), 0xd000, 0)]);
                assert_eq!(m.u16(LIGHT_VIS + MASKS_USED).unwrap(), 1);
                assert_eq!(m.u32(LIGHT_VIS + MASK_WORDS).unwrap(), 0b11, "ordinals 0 and 1");
            } else {
                assert_eq!(rows, [row(handle(0), 0xf800, u16::MAX), row(handle(1), 0xd000, u16::MAX)]);
                assert_eq!(m.u16(LIGHT_VIS + MASKS_USED).unwrap(), 0);
            }
            assert_eq!(m.u32(OBJECT_STAMPS).unwrap(), EPOCH);
            assert_eq!(m.u32(OBJECT_STAMPS + 4).unwrap(), EPOCH);
            assert_eq!(m.u32(OBJECT_STAMPS + 8).unwrap(), 0, "the unreached object is not stamped");
        }
    }

    #[test]
    fn what_the_guest_would_not_do_is_refused() {
        let cases: [(&str, fn(&mut FakeGuest), Refusal); 4] = [
            ("a stamped slot", |m| {
                m.put_u32(OBJECT_STAMPS + 4, EPOCH);
            }, Refusal::Layout),
            ("a list that has rows", |m| {
                m.put_u16(LIST + 4, 1);
            }, Refusal::Unsupported(UnsupportedRefusal::PriorRows {
                list: "object",
                count: 1,
            })),
            ("a mode past the three", |m| {
                m.put_u32(LIGHT_VIS + MODE, 3);
            }, Refusal::Layout),
            ("a stale handle", |m| {
                m.put_u16(OBJ_DATA + 12, 2);
            }, Refusal::Layout),
        ];
        for (name, edit, refusal) in cases {
            let mut m = guest(false);
            edit(&mut m);
            assert_eq!(gather(&m, &cpu()).1.err(), Some(refusal), "{name}");
        }
    }
}
