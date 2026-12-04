//! The main visibility struct `0x00547f88` (V) as retail's gather
//! `0x001320f0` leaves it for the effects (docs/rewrites/native-render/objects/native-particles.md,
//! "The per-view update"). The native views gather in Rust
//! (`scene_step::game_record`) and run neither the reset `0x001348e0` nor
//! `SCENE_GEOMETRY_GATHER` `0x00134390`, so V's visible-cluster bits
//! stayed 0 and the particle selection `0x00174220` chose no system. This
//! writes what the particle code reads:
//!
//! - the reset: the cluster bits `V+0x21c` (64 bytes) cleared, the
//!   cluster regions `V+0x1c` (512 bytes) filled with `0xff`;
//! - `0x00134390` (`0x001343c0`..`0x00134416`): for region `i`, its
//!   cluster's bit set and `V+0x1c[cluster] = i`;
//! - the region buffer `[V]` the flood fills (`0x00173130`, `0x00172ee0`):
//!   the frustum count, the view's window record at `+0x94`, the region
//!   rows and the windows, read by `0x00165010` and `0x00181800`.
//!
//! The region buffer's sorted order (`+0x1770`, `0x0013de30`) and a
//! window's rectangle (`+0x10`) are not written: no reader the native
//! views leave to the guest takes them. A window whose rectangle makes no
//! frustum takes no slot here; in retail it takes one its region does not
//! count (`0x00172f4d`).

use engine::render_loop::occlusion::guest::MAIN_VIS;
use engine::visibility_setup::vis;
use guest_layout::memory::{GuestMemory, MemFault};
use scene_extract::visibility::GameSections;
use scene_extract::visibility::flood::{MAX_REGIONS, MAX_WINDOWS};
use scene_extract::visibility::frusta::Frustum;
use scene_extract::visibility::guest::regions;
use scene_extract::visibility::objects::Clip;

/// The view's own window record in the region buffer: frustum 0 (`+4`)
/// at its `+0x90`, which `0x00174420` tests a system of a definition with
/// bit 9 against (`0x00174785`).
const VIEW_WINDOW: u32 = 0x94;
/// A window record's frustum index (`0x00163df8`) and region (`0x00172f79`).
const WINDOW_FRUSTUM: u32 = 0x0;
const WINDOW_REGION: u32 = 0x4;
/// A row's per-frustum window counts (`+2`) and first windows (`+0xe`).
const ROW_GROUPS: u32 = 6;
/// The clusters `V+0x1c` and `V+0x21c` hold.
const CLUSTERS: u16 = 0x200;

/// Writes V for the view `visible` gathered.
pub(super) fn publish(m: &mut dyn GuestMemory, visible: &GameSections) -> Result<(), MemFault> {
    m.write(MAIN_VIS + vis::CLUSTER_BITS, &[0; 0x40])?;
    m.write(MAIN_VIS + vis::VISITED, &[0xff; CLUSTERS as usize])?;
    let buffer = m.u32(MAIN_VIS)?;
    if buffer == 0 {
        crate::gap::once(format_args!(
            "one_frame: the main view's region buffer [0x00547f88] is null"
        ));
        return Ok(());
    }
    m.set_u16(buffer + regions::FRUSTA, 1)?;
    if let Some(view) = &visible.view {
        put_window(m, buffer + VIEW_WINDOW, view)?;
    }
    let windows: &[(u16, Frustum)] = match &visible.clip {
        Clip::Frusta(windows) => &windows.0,
        _ => &[],
    };
    let mut slots = 0u16;
    let reached = &visible.clusters[..visible.clusters.len().min(MAX_REGIONS)];
    for (region, &cluster) in reached.iter().enumerate() {
        assert!(
            cluster < CLUSTERS,
            "one_frame: visible cluster {cluster} past V's cluster bits"
        );
        let region = region as u32;
        let row = buffer + regions::ROWS + regions::ROW_STRIDE * region;
        let first = slots;
        for (_, frustum) in windows.iter().filter(|(c, _)| *c == cluster) {
            if usize::from(slots) >= MAX_WINDOWS {
                break;
            }
            let slot = buffer + regions::WINDOWS + regions::WINDOW_STRIDE * u32::from(slots);
            m.set_u32(slot + WINDOW_FRUSTUM, 0)?;
            m.set_u32(slot + WINDOW_REGION, region)?;
            put_window(m, slot, frustum)?;
            slots += 1;
        }
        m.set_u16(row, cluster)?;
        for group in 0..ROW_GROUPS {
            let (count, start) = if group == 0 && slots > first {
                (slots - first, first)
            } else {
                (0, u16::MAX)
            };
            m.set_u16(row + regions::ROW_WINDOWS + 2 * group, count)?;
            m.set_u16(row + regions::ROW_FIRST + 2 * group, start)?;
        }
        let word = MAIN_VIS + vis::CLUSTER_BITS + 4 * u32::from(cluster >> 5);
        let bits = m.u32(word)? | 1 << (cluster & 31);
        m.set_u32(word, bits)?;
        m.set_u8(MAIN_VIS + vis::VISITED + u32::from(cluster), region as u8)?;
    }
    // What the struct's caps left out (`native_render::vr_cull`): the
    // clusters past its regions and the windows of the reached clusters
    // past its slots.
    let wanted = windows.iter().filter(|(c, _)| reached.contains(c)).count();
    native_render::vr_cull::note_gather(
        visible.clusters.len(),
        visible.clusters.len() - reached.len(),
        wanted.saturating_sub(usize::from(slots)),
    );
    m.set_u16(buffer + regions::COUNT, reached.len() as u16)?;
    m.set_u16(buffer + regions::WINDOW_COUNT, slots)?;
    Ok(())
}

/// A window record's box (`+0x60`) and planes (`+0x78`).
fn put_window(m: &mut dyn GuestMemory, record: u32, frustum: &Frustum) -> Result<(), MemFault> {
    let mut bytes = [0u8; 0x78];
    let floats = frustum.bounds.iter().chain(frustum.planes.iter().flatten());
    for (chunk, v) in bytes.chunks_exact_mut(4).zip(floats) {
        chunk.copy_from_slice(&v.to_le_bytes());
    }
    m.write(record + regions::WINDOW_BOUNDS, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_extract::visibility::frusta::WindowFrusta;

    const BUFFER: u32 = 0x0060_0000;

    fn memory() -> guest_layout::FlatMemory {
        let mut m = guest_layout::FlatMemory::new(0x0054_0000, 0x0010_0000 + 0x30000);
        m.set_u32(MAIN_VIS, BUFFER).unwrap();
        m
    }

    fn frustum(k: f32) -> Frustum {
        Frustum {
            bounds: [k, k + 1.0, k + 2.0, k + 3.0, k + 4.0, k + 5.0],
            planes: [[k; 4]; 6],
        }
    }

    fn sections(clusters: Vec<u16>, windows: Vec<(u16, Frustum)>) -> GameSections {
        GameSections {
            start: clusters.first().copied().unwrap_or(u16::MAX),
            clusters,
            placements: Vec::new(),
            objects: Vec::new(),
            clip: Clip::Frusta(WindowFrusta(windows)),
            view: Some(frustum(9.0)),
            rejected: Vec::new(),
            facts: Default::default(),
        }
    }

    #[test]
    fn the_regions_set_the_cluster_bits_the_particle_selection_reads() {
        let mut m = memory();
        // A stale cluster from the last frame is cleared.
        m.set_u32(MAIN_VIS + vis::CLUSTER_BITS, 1 << 4).unwrap();
        let visible = sections(
            vec![37, 2],
            vec![(37, frustum(1.0)), (2, frustum(2.0)), (2, frustum(3.0))],
        );
        publish(&mut m, &visible).unwrap();
        // 0x005481a4, the word `0x0017429d`..`0x001742a9` tests.
        assert_eq!(m.u32(0x0054_81a4).unwrap(), 1 << 2);
        assert_eq!(m.u32(0x0054_81a4 + 4).unwrap(), 1 << 5);
        // 0x00547fa4 + cluster, the region `0x00174759` reads.
        assert_eq!(
            (
                m.u8(0x0054_7fa4 + 37).unwrap(),
                m.u8(0x0054_7fa4 + 2).unwrap()
            ),
            (0, 1)
        );
        assert_eq!(m.u8(0x0054_7fa4 + 4).unwrap(), 0xff);
    }

    #[test]
    fn the_region_buffer_holds_each_regions_windows_as_0x00165010_reads_them() {
        let mut m = memory();
        let visible = sections(
            vec![37, 2],
            vec![(37, frustum(1.0)), (2, frustum(2.0)), (2, frustum(3.0))],
        );
        publish(&mut m, &visible).unwrap();
        assert_eq!(m.u16(BUFFER).unwrap(), 1, "one view frustum");
        assert_eq!(
            (
                m.u16(BUFFER + 0xa6c).unwrap(),
                m.u16(BUFFER + 0x1970).unwrap()
            ),
            (2, 3)
        );
        let row = |i: u32, at: u32| m.u16(BUFFER + 0xa6e + 0x1a * i + at).unwrap();
        assert_eq!((row(0, 0), row(0, 2), row(0, 0xe)), (37, 1, 0));
        assert_eq!((row(1, 0), row(1, 2), row(1, 0xe)), (2, 2, 1));
        assert_eq!(
            (row(1, 4), row(1, 0x10)),
            (0, 0xffff),
            "no windows past frustum 0"
        );
        let window = |w: u32| BUFFER + 0x1974 + 0x108 * w;
        assert_eq!(m.u32(window(2) + 4).unwrap(), 1, "the window's region");
        assert_eq!(m.f32(window(2) + 0x60).unwrap(), 3.0);
        assert_eq!(m.f32(window(2) + 0x78 + 0x5c).unwrap(), 3.0);
        assert_eq!(
            m.f32(BUFFER + 0xf4).unwrap(),
            9.0,
            "the view's own box at [V] + 0x94 + 0x60"
        );
    }

    #[test]
    fn no_view_leaves_no_cluster_visible() {
        let mut m = memory();
        m.set_u32(MAIN_VIS + vis::CLUSTER_BITS, u32::MAX).unwrap();
        publish(&mut m, &sections(Vec::new(), Vec::new())).unwrap();
        assert_eq!(m.u32(0x0054_81a4).unwrap(), 0);
        assert_eq!(m.u16(BUFFER + 0xa6c).unwrap(), 0);
    }
}
