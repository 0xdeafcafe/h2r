//! The weather plates of the open view (`0x00037a60`, called per block
//! element by the weather pass `0x00036b50` at `0x00036eca`), as
//! [`frame_scene::WeatherPlate`] effect items.
//!
//! The pass takes the view's visible clusters (the list at `0x00547f94`),
//! each cluster's weather palette index (`+0x76` of its `0xb0`-byte record
//! in the scenario table at `[0x004e0348] + 0xa0`), and for each palette
//! entry in use (`[0x004e0348] + 0x88`, `0x88` bytes each, tag `+0x24`) the
//! `weat` tag's block of `0x3a8`-byte elements (`+8` count, `+0xc` array).
//! Each element is one plate. Its scroll, its size and how much of it is seen
//! are what the guest's update `0x00037260` keeps at `element + 0xb8 * player`
//! (`player` is `[0x00485600]`). That update is not in the image, so they are
//! worked out here, before each player's eye ([`weather_plates`]).
//!
//! What is not here: whether the guest draws a plate at all depends on its
//! placement test `0x0003a5c0`, which is native-render's
//! (`native_render::weather_scene::placed`).

use std::sync::{Mutex, PoisonError};

use frame_scene::effect::{EffectItem, WeatherPlate};
use frame_scene::{BuildError, SceneBuilder};
use weather_plates::{Eye, Moving, Sheet, Tag};

use crate::GuestRead;

/// The scenario's weather tables: palette count `+0x84`, palette `+0x88`,
/// cluster records `+0xa0`.
pub const SCENARIO: u32 = 0x004e_0348;
/// The tag instance table: 16-byte entries, the tag's data at `+8`.
pub const TAGS: u32 = 0x004e_3b44;
/// The visible-cluster list (`+4` count, `+0xc` values).
pub const CLUSTERS: u32 = 0x0054_7f94;
/// The view's player and window shorts.
pub const PLAYER: u32 = 0x0048_5600;
pub const WINDOW_TOP_LEFT: u32 = 0x0048_5648;
pub const WINDOW_BOTTOM_RIGHT: u32 = 0x0048_564c;
/// The depth scale (`[0x0048565c]`) and least result (`[0x00485658]`) the
/// plate's placement reads.
pub const DEPTH_SCALE: u32 = 0x0048_565c;
pub const DEPTH_LIMIT: u32 = 0x0048_5658;

const PALETTE_STRIDE: u32 = 0x88;
const CLUSTER_STRIDE: u32 = 0xb0;
const ELEMENT_STRIDE: u32 = 0x3a8;
/// The guest's cap on weather systems in use.
const MAX_SYSTEMS: u32 = 8;
const MAX_ELEMENTS: u32 = 64;
/// The render clock, a double in seconds.
const CLOCK: u32 = 0x0048_58a0;

/// A weather tag in motion before one player's eye.
struct Seen {
    data: u32,
    player: u8,
    tag: Tag,
    moving: Moving,
    at: f64,
    sheets: Vec<Sheet>,
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

/// The sheets of the weather tag at `data` now, in the order of its elements.
/// A second view of one player at one moment has those of the first.
fn sheets(mem: &dyn GuestRead, data: u32, (count, elements): (u32, u32), player: u8, eye: &Eye) -> Option<Vec<Sheet>> {
    let mut root = vec![0; weather_plates::ROOT];
    let mut plates = vec![0; count as usize * weather_plates::ELEMENT];
    mem.read_bytes(data, &mut root)?;
    mem.read_bytes(elements, &mut plates)?;
    let tag = Tag::read(&root, &plates)?;
    let now = f64::from_bits(u64::from(mem.read_u32(CLOCK)?) | u64::from(mem.read_u32(CLOCK + 4)?) << 32);
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    // Another map has another tag there, and a clock that went back is a new
    // start.
    seen.retain(|s| (s.data, s.player) != (data, player) || (s.tag == tag && s.at <= now));
    let n = seen.iter().position(|s| (s.data, s.player) == (data, player)).unwrap_or_else(|| {
        // As many as every player's systems.
        if seen.len() >= 4 * MAX_SYSTEMS as usize {
            seen.remove(0);
        }
        let moving = Moving::new(&tag);
        seen.push(Seen { data, player, tag, moving, at: now, sheets: Vec::new() });
        seen.len() - 1
    });
    let s = &mut seen[n];
    if s.sheets.is_empty() || s.at < now {
        s.sheets = s.moving.step(&s.tag, eye, (now - s.at) as f32).collect();
        s.at = now;
    }
    Some(s.sheets.clone())
}

fn eye(camera: &frame_scene::RenderCamera) -> Eye {
    Eye { at: camera.position, forward: camera.forward, up: camera.up, fov: camera.fov }
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

/// The plate of the element at `at` for `player` in `window`
/// ([`view`]), as `0x00037a60` reads it, with its `sheet` now; `None` when a
/// word does not read.
pub fn plate(mem: &dyn GuestRead, at: u32, index: u16, player: u8, window: [i16; 4], sheet: &Sheet) -> Option<WeatherPlate> {
    let f = |off: u32| mem.read_f32(at.checked_add(off)?);
    let layer_scale = [f(0x48)?, f(0x4c)?, f(0x50)?];
    Some(WeatherPlate {
        element: index,
        player,
        window,
        bitmaps: [mem.read_u32(at + 4)?, mem.read_u32(at + 0xc)?, mem.read_u32(at + 0x14)?],
        layer_scale,
        scroll: sheet.scroll,
        extent: [f(0x80)?, f(0x84)?],
        size: sheet.size,
        tint: sheet.seen.map(clamp01),
        fill: [clamp01(f(0x98)?), clamp01(f(0x9c)?), clamp01(f(0xa0)?)],
        scale: mem.read_f32(DEPTH_SCALE)?,
        limit: mem.read_f32(DEPTH_LIMIT)?,
    })
}

/// The view's player (`[0x00485600]`) and window (left, top, right,
/// bottom).
pub fn view(mem: &dyn GuestRead) -> Option<(u8, [i16; 4])> {
    let player = mem.read_u32(PLAYER)? as u8;
    let (top_left, bottom_right) = (mem.read_u32(WINDOW_TOP_LEFT)?, mem.read_u32(WINDOW_BOTTOM_RIGHT)?);
    // Left and right are the high halves.
    Some((player, [(top_left >> 16) as i16, top_left as i16, (bottom_right >> 16) as i16, bottom_right as i16]))
}

/// The plates of the open view, in the guest's order: palette entries in
/// use ascending, each tag's elements in order. Returns how many were put in
/// the view, and how many elements did not read. `None` when the view's
/// tables do not read at all.
pub fn extract(mem: &dyn GuestRead, builder: &mut SceneBuilder) -> Result<Option<(u32, u32)>, BuildError> {
    let Some(list) = mem.read_u32(CLUSTERS).filter(|&l| l != 0) else { return Ok(None) };
    let (Some(count), Some(values)) = (mem.read_u32(list + 4), mem.read_u32(list + 0xc)) else { return Ok(None) };
    let visible: Vec<_> = (0..(count & 0xffff)).filter_map(|n| mem.read_u32(values + 4 * n).map(|id| id as u16)).collect();
    let Some((player, window)) = view(mem) else { return Ok(None) };
    extract_clusters(mem, &visible, player, window, builder)
}

pub fn extract_clusters(mem: &dyn GuestRead, visible: &[u16], player: u8, window: [i16; 4],
    builder: &mut SceneBuilder) -> Result<Option<(u32, u32)>, BuildError> {
    let Some(scenario) = mem.read_u32(SCENARIO).filter(|&s| s != 0) else { return Ok(None) };
    let (Some(palette_count), Some(palette), Some(clusters)) = (
        mem.read_u32(scenario + 0x84), mem.read_u32(scenario + 0x88), mem.read_u32(scenario + 0xa0),
    ) else { return Ok(None) };
    let Some(eye) = builder.view().map(|v| eye(&v.camera)) else { return Ok(None) };
    let mut used = [false; MAX_SYSTEMS as usize];
    for &cluster in visible {
        let cluster = u32::from(cluster);
        let Some(w) = mem.read_u32(clusters + cluster * CLUSTER_STRIDE + 0x74).map(|w| (w >> 16) as u16) else { continue };
        if u32::from(w) < palette_count.min(MAX_SYSTEMS)
            && mem.read_u32(palette + u32::from(w) * PALETTE_STRIDE + 0x24).is_some_and(|t| t != u32::MAX)
        {
            used[usize::from(w)] = true;
        }
    }
    let (mut put, mut unread) = (0, 0);
    for (system, _) in used.iter().enumerate().filter(|(_, u)| **u) {
        let id = mem.read_u32(palette + system as u32 * PALETTE_STRIDE + 0x24).unwrap_or(u32::MAX);
        let data = mem
            .read_u32(TAGS)
            .and_then(|t| mem.read_u32(t + (id & 0xffff) * 16 + 8));
        let (Some(data), true) = (data, id != u32::MAX) else {
            unread += 1;
            continue;
        };
        let (Some(n), Some(elements)) = (mem.read_u32(data + 8), mem.read_u32(data + 0xc)) else {
            unread += 1;
            continue;
        };
        let n = n.min(MAX_ELEMENTS);
        let Some(sheets) = sheets(mem, data, (n, elements), player, &eye) else {
            unread += n;
            continue;
        };
        for (e, sheet) in (0..n).zip(&sheets) {
            match plate(mem, elements + e * ELEMENT_STRIDE, e as u16, player, window, sheet) {
                Some(p) => {
                    builder.push_effect(EffectItem::WeatherPlate(p))?;
                    put += 1;
                }
                None => unread += 1,
            }
        }
    }
    Ok(Some((put, unread)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Mem;
    use frame_scene::{SceneId, Stamp, ViewKey, ViewKind};

    const SC: u32 = 0x0200_0000;
    const PAL: u32 = 0x0201_0000;
    const CL: u32 = 0x0202_0000;
    const LIST: u32 = 0x0203_0000;
    const VALS: u32 = 0x0203_0100;
    const TAGS_AT: u32 = 0x0204_0000;
    const WEAT: u32 = 0x0205_0000;
    const ELEMENTS: u32 = 0x0206_0000;

    /// One visible cluster (2) in weather system 1, whose tag has two elements.
    fn world(m: &mut Mem, player: u32) {
        m.w(SCENARIO, SC);
        m.w(SC + 0x84, 2);
        m.w(SC + 0x88, PAL);
        m.w(SC + 0xa0, CL);
        m.w(CLUSTERS, LIST);
        m.w(LIST + 4, 1);
        m.w(LIST + 0xc, VALS);
        m.w(VALS, 2);
        m.w(CL + 2 * CLUSTER_STRIDE + 0x74, 1 << 16);
        m.w(PAL + PALETTE_STRIDE + 0x24, 0xe700_0003);
        m.w(PAL + 0x24, u32::MAX);
        m.w(TAGS, TAGS_AT);
        m.w(TAGS_AT + 3 * 16 + 8, WEAT);
        m.w(WEAT + 8, 2);
        m.w(WEAT + 0xc, ELEMENTS);
        m.w(PLAYER, player);
        m.f(DEPTH_SCALE, 2.0);
        m.f(DEPTH_LIMIT, 0.25);
        // Window: left 10, top 20, right 650, bottom 500.
        m.w(WINDOW_TOP_LEFT, 10 << 16 | 20);
        m.w(WINDOW_BOTTOM_RIGHT, 650 << 16 | 500);
        for e in 0..2 {
            let at = ELEMENTS + e * ELEMENT_STRIDE;
            m.w(at + 4, 0xe600_0000 + e);
            m.w(at + 0xc, 0xe600_0010);
            m.w(at + 0x14, 0xe600_0020);
            for i in 0..3 {
                m.f(at + 0x48 + 4 * i, 2.0);
            }
            m.f(at + 0x80, 1.5);
            m.f(at + 0x84, 2.5);
            // The fill colour, read from the element itself.
            for (i, v) in [0.25f32, 0.5, 2.0].into_iter().enumerate() {
                m.f(at + 0x98 + 4 * i as u32, v);
            }
            for (i, v) in [0.5f32, 0.25, 0.0].into_iter().enumerate() {
                m.f(at + 0x88 + 4 * i as u32, v);
                // They fall at two units a second.
                m.f(at + 0x2c + 12 * i as u32, -2.0);
            }
        }
    }

    fn plates(player: u32) -> Vec<WeatherPlate> {
        plates_at(player, 0, 0.0)
    }

    /// `weat` keeps each test's tag at a place of its own: what moves is held
    /// from one frame to the next.
    fn plates_at(player: u32, weat: u32, clock: f64) -> Vec<WeatherPlate> {
        let mut m = Mem::default();
        for (from, len) in [(WEAT + weat, 0xb0), (ELEMENTS, 2 * ELEMENT_STRIDE)] {
            (0..len).step_by(4).for_each(|at| m.w(from + at, 0));
        }
        world(&mut m, player);
        m.w(TAGS_AT + 3 * 16 + 8, WEAT + weat);
        m.w(WEAT + weat + 8, 2);
        m.w(WEAT + weat + 0xc, ELEMENTS);
        m.w(CLOCK, clock.to_bits() as u32);
        m.w(CLOCK + 4, (clock.to_bits() >> 32) as u32);
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(
            ViewKey { kind: ViewKind::Game, player: player as u8, view: 0 },
            frame_scene::RenderCamera {
                position: [0.0; 3],
                forward: [1.0, 0.0, 0.0],
                up: [0.0, 0.0, 1.0],
                fov: 1.0,
                projection_xy: None,
                viewport: [0, 0, 480, 640],
                near: 0.1,
                far: 100.0,
            },
        )
        .unwrap();
        assert_eq!(extract(&m, &mut b).unwrap(), Some((2, 0)));
        let s = b.seal(Stamp::default()).unwrap();
        s.views[0].effects.plates().cloned().collect()
    }

    #[test]
    fn a_plate_scrolls_per_player() {
        let (p0, p2) = (plates(0), plates(2));
        assert_eq!(p0.iter().map(|p| p.element).collect::<Vec<_>>(), [0, 1]);
        assert_eq!(p2[1].player, 2);
        // The first moment: nothing has moved, and the layers are as they stand.
        assert_eq!(p0[0].scroll, [[0.0; 2]; 3]);
        assert_eq!(p0[0].size, [2.0; 3]);
        assert_eq!(p0[0].tint, [0.5, 0.25, 0.0], "how much of each is seen");
        assert_eq!(p0[0].fill, [0.25, 0.5, 1.0], "the element's fill, clamped");
        assert_eq!((p0[0].window, p0[0].extent), ([10, 20, 650, 500], [1.5, 2.5]));
        assert_eq!((p0[0].scale, p0[0].limit), (2.0, 0.25));
        assert_eq!(p0[1].bitmaps, [0xe600_0001, 0xe600_0010, 0xe600_0020]);
    }

    /// A twentieth of a second at two units a second and two pictures a unit,
    /// once however often the moment is looked at.
    #[test]
    fn a_plate_falls_with_the_render_clock() {
        plates_at(0, 0x1000, 1.0);
        for _ in 0..2 {
            let now = plates_at(0, 0x1000, 1.05);
            let [x, y] = now[0].scroll[0];
            assert!(x.abs() < 1e-4 && (y - 0.8).abs() < 1e-4, "{x} {y}");
        }
        assert_eq!(plates_at(0, 0x1000, 0.5)[0].scroll[0], [0.0; 2], "a clock that went back starts again");
    }
}
