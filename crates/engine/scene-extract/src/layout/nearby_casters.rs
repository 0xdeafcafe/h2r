//! A game view's object shadow casters from the live object pool
//! (`GuestRead::with_sim_objects`), as retail's object shadow list chooses
//! them (docs/engine/native-render/lighting/native-shadows.md, "The
//! object shadows in the one frame"):
//!
//! 1. the candidates: every root whose sphere meets the view's frustum, and
//!    every one outside it whose shadow can reach the view, that
//!    `0x0003d7f0` finds eligible ([`eligibility`]), the first 32 in pool
//!    order (`0x00033493`), each a row of the lights' kind
//!    (`0x00033400`): the object, its eligibility fade, its projected size
//!    ([`projected_size`]) and whether it is the view's own player
//!    (`0x0003e9c0`);
//! 2. the view's history ([`Ranking`]) merges them and ranks them
//!    (`engine::render::light_gather::history`, `0x0004a7c0`,
//!    `0x0004ac30`, with the limit 4 and step 0.005 of `0x000335a5`): the
//!    first four fade in, the rest fade out;
//! 3. each ranked row draws at its lighting sample's strength times the
//!    eligibility fade times the row's faded weight (`0x0003239c`,
//!    `0x00032438`), when that is above the draw threshold.
//!
//! The root, sphere and lighting sample reads follow the mask draw
//! (0x32350) and 0x3dc90. The frame graph's object-shadow stage draws them
//! (`native_render::frame_graph`, docs/engine/native-render/native-renderer.md).
use super::{object_nodes::TAG_INSTANCES, objects};
use crate::GuestRead;
use engine::render::light_gather::history::{self, History};
use engine::render::light_gather::VisibleLight;
use engine::render::object_fade::{fade_byte, fades};
use frame_scene::{Camera, NearbyCaster};

const REACH: f32 = 8.0;
/// Rows `0x00033400` gathers (`0x00033493`).
const LIMIT: usize = 32;
/// The ranking's target and fade step the call site pushes (`0x000335a9`,
/// `0x000335a4`: 4 and the single-precision 0.005).
pub const RANK_LIMIT: usize = 4;
pub const RANK_STEP: u32 = 0x3ba3_d70a;
/// Default sample base used by the root branch at 0x0003dcb7.
pub const DEFAULT_LIGHTING: u32 = 0x004d_e2f4;

/// The view globals the eligibility and the row read.
/// The camera position `0x00030c60`'s centre is measured from.
pub const CAMERA: u32 = 0x004b_9da0;
/// The camera's distance scale (camera `+0x2c`).
pub const CAMERA_DISTANCE_SCALE: u32 = 0x004b_9dcc;
/// Byte: every object at its full LOD (`0x0004bafc`).
pub const FORCE_FULL_LOD: u32 = 0x004b_a019;
/// The game time globals: `+4` seconds a tick, `+8` the tick.
pub const GAME_TIME: u32 = 0x0051_0c54;
/// The view's local player (`0x0003e9c9`), -1 none.
pub const LOCAL_PLAYER: u32 = 0x004b_9ed8;
/// The players' cameras, 320 bytes each (`0x00155760`).
pub const CAMERA_CONTROLLER: u32 = 0x004e_8c44;
/// The first-person camera's update (`0x00155760` compares `+0xc`).
pub const FIRST_PERSON_CAMERA: u32 = 0x0023_c110;
/// The local players' identities (`[+0xc + 4·player]`, `0x0003ea0b`).
pub const PLAYER_IDENTITIES: u32 = 0x004e_8c20;
/// The render override; `+5` set freezes the ranking.
pub const OVERRIDE: u32 = 0x0051_0c50;
pub use engine::render::light_gather::visible::{PIXEL_SCALE, PROJECTION_DEPTH};

/// The XBE's constants the routines read: 1/255 (`0x0045dbb4`), the two
/// seconds a dead biped's shadow holds and the size factor (both
/// `0x0045dc0c`), the depth floor (`0x0045dc68`), the fade span in radii
/// (`0x0045dda8`) and the fade floor (`0x0045df60`).
const BYTE_FRACTION: u32 = 0x3b80_8081;
const DEAD_HOLD: f32 = 2.0;
const SIZE_FACTOR: f32 = 2.0;
const MIN_DEPTH: u32 = 0x3dcc_cccd;
const FADE_SPAN_RADII: f32 = 7.0;
const FADE_MIN: u32 = 0x3dc2_8f5c;

/// What `0x0003d7f0` reads of a root object (the parent branch at
/// `0x0003da4c` takes only attached objects).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    /// Body `+6` bit 0 (`0x0003d83e`).
    pub hidden: bool,
    /// The definition's word `+0x18` (`0x0003d84c`): 0 bipeds and vehicles
    /// only, 2 any type, anything else none.
    pub policy: i16,
    /// Body `+0xaa`, signed (`0x0003d831`).
    pub body_kind: i8,
    /// Header `+3` (`0x0003da82`).
    pub header_kind: u8,
    /// `0x0004baf0`'s detail byte for the object's distance.
    pub detail: u8,
    /// Body `+0x10a` bit 2: the body is depleted (`0x0003d97b`).
    pub depleted: bool,
    /// The game tick less body `+0xbc` (`0x0003d998`).
    pub since: i32,
    /// Seconds a tick (game time `+4`).
    pub tick_seconds: f32,
    /// A unit's camouflage, body `+0x2b0`.
    pub camouflage: f32,
}

/// `0x0003d7f0`'s answer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Verdict {
    pub eligible: bool,
    /// Its second argument: the shadow's fade.
    pub fade: f32,
    /// Its third: body `+0xaa` is 12, a creature.
    pub creature: bool,
}

/// `pin(v, 0, 1)` as the routine compares: a NaN stays.
fn clamp01(v: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// `0x0003d7f0` for a root object. The fade is the detail byte over 255;
/// a depleted biped's replaces it with one that holds two seconds past
/// the tick at body `+0xbc` and is gone a second later; a biped's
/// camouflage within `[0, 1]` scales it, and any unit's camouflage scales
/// it again. An object whose fade ends at zero is not eligible.
pub fn eligibility(f: &Facts) -> Verdict {
    let one = 1.0f32;
    let mut fade = 0.0f32;
    let mut eligible = false;
    let admitted = !f.hidden
        && match f.policy {
            0 => matches!(f.body_kind, 0 | 1),
            2 => true,
            _ => false,
        };
    if admitted {
        // 0x0003d956: cvtsi2ss of the byte, times 1/255.
        fade = f32::from(f.detail) * f32::from_bits(BYTE_FRACTION);
        if fade > 0.0 {
            eligible = true;
            if f.body_kind == 0 {
                if f.depleted {
                    // 0x0003d990..0x0003d9f6.
                    let gone = (f.since as f32) * f.tick_seconds - DEAD_HOLD;
                    fade = one - gone;
                    if 0.0 > fade {
                        fade = 0.0;
                        eligible = false;
                    } else if fade > one {
                        fade = one;
                    } else if !(fade > 0.0) {
                        eligible = false;
                    }
                }
                // 0x0003d9fb..0x0003da42: only a level the pin leaves
                // unchanged (`ucomiss`, `jp`) scales the fade.
                if clamp01(f.camouflage) == f.camouflage {
                    fade = (one - f.camouflage) * fade;
                }
            }
        }
    }
    // 0x0003da82..0x0003dad3: header type 0 or 1.
    if matches!(f.header_kind & 31, 0 | 1) {
        fade = (one - clamp01(f.camouflage)) * fade;
        if !(fade > 0.0 || fade.is_nan()) {
            eligible = false;
        }
    }
    Verdict { eligible, fade, creature: f.body_kind == 12 }
}

/// A row's priority (`0x000334ba`..`0x00033549`): the sphere's radius over
/// its absolute depth along the view's depth row (at least 0.1), times the
/// pixel scale and 2.
pub fn projected_size(centre: [f32; 3], radius: f32, depth_row: [f32; 4], pixel_scale: f32) -> f32 {
    let [x, y, z, w] = depth_row;
    let signed = ((z * centre[2] + x * centre[0]) + y * centre[1]) + w;
    // COMISS/JAE keeps a negative zero; the unordered case subtracts.
    let distance = if signed >= 0.0 { signed } else { 0.0 - signed };
    let minimum = f32::from_bits(MIN_DEPTH);
    let depth = if distance > minimum { distance } else { minimum };
    ((pixel_scale / depth) * radius) * SIZE_FACTOR
}

/// `0x0004baf0`'s detail fade for a model's last LOD distance: the
/// distances at `hlmt +0x28` (`+0x24` the LOD count), `distance` the
/// scaled camera distance.
fn detail_fade(distance: f32, radius: f32, last_lod: f32) -> f32 {
    fades(distance, radius * FADE_SPAN_RADII, last_lod, f32::from_bits(FADE_MIN), 0.0, 0.0, 1.0).1
}

/// Each view's object-shadow history across frames (`0x005246f8 +
/// 0x484·view` at retail), and the frame the last merge stamped.
#[derive(Clone, Debug, Default)]
pub struct Ranking {
    views: [History; 4],
    frame: u32,
}

impl Ranking {
    /// View `view`'s history (the index clamped to the last, as
    /// `0x00033403` clamps `0x004b9ed4`).
    pub fn history(&self, view: usize) -> &History {
        &self.views[view.min(3)]
    }
}

fn pool_word(pool: &dyn guest_layout::Mem, addr: u32) -> Option<u32> {
    let mut b = [0; 4];
    pool.read_bytes(addr, &mut b).ok()?;
    Some(u32::from_le_bytes(b))
}

fn byte(m: &dyn GuestRead, addr: u32) -> Option<u8> {
    let mut b = [0];
    m.read_bytes(addr, &mut b)?;
    Some(b[0])
}

fn tag_data(m: &dyn GuestRead, datum: u32) -> Option<u32> {
    let tag = m
        .read_u32(TAG_INSTANCES)
        .filter(|&p| p != 0)?
        .checked_add((datum & 0xffff) * 16)?;
    m.read_u32(tag.checked_add(8)?).filter(|&p| p != 0)
}

/// The view globals, read once a view.
struct Globals {
    camera: [f32; 3],
    distance_scale: f32,
    force_full_lod: bool,
    depth_row: [f32; 4],
    pixel_scale: f32,
    player: u32,
}

impl Globals {
    fn read(m: &dyn GuestRead) -> Option<Self> {
        let f = |a: u32| m.read_f32(a);
        let [x, y, z, w] = PROJECTION_DEPTH;
        Some(Self {
            camera: [f(CAMERA)?, f(CAMERA + 4)?, f(CAMERA + 8)?],
            distance_scale: f(CAMERA_DISTANCE_SCALE)?,
            force_full_lod: byte(m, FORCE_FULL_LOD)? != 0,
            depth_row: [f(x)?, f(y)?, f(z)?, f(w)?],
            pixel_scale: f(PIXEL_SCALE)?,
            player: m.read_u32(LOCAL_PLAYER)?,
        })
    }
}

/// The ranking is frozen (`0x00510c50`, its `+5`).
fn frozen(m: &dyn GuestRead) -> bool {
    m.read_u32(OVERRIDE)
        .filter(|&s| s != 0)
        .and_then(|s| byte(m, s.checked_add(5)?))
        .is_some_and(|b| b != 0)
}

/// `0x0004baf0`'s detail byte for a root at `distance`.
fn detail_byte(m: &dyn GuestRead, g: &Globals, body_flags: u32, definition: u32, radius: f32, distance: f32) -> Option<u8> {
    if g.force_full_lod || body_flags & (1 << 19) != 0 {
        return Some(u8::MAX);
    }
    let model = m.read_u32(tag_data(m, definition)?.checked_add(0x38)?)?;
    if model == u32::MAX {
        return Some(0);
    }
    let distances = tag_data(m, model)?.checked_add(0x28)?;
    let count = byte(m, distances.checked_add(0x24)?)? as i32 | (byte(m, distances.checked_add(0x25)?)? as i32) << 8;
    let range = 4 - count;
    let last_lod = if range <= 0 { f32::MAX } else { m.read_f32(distances.checked_add(0xc + range.min(4) as u32 * 4)?)? };
    fade_byte(detail_fade(distance, radius, last_lod))
}

/// `0x0003e9c0` for a root: the view's player is in its first-person
/// camera and the root is that player's biped.
fn local_owner(m: &dyn GuestRead, pool: &dyn guest_layout::Mem, g: &Globals, header_kind: u8, body: u32) -> bool {
    let player = g.player;
    if player == u32::MAX {
        return false;
    }
    let camera = CAMERA_CONTROLLER.wrapping_add(player.wrapping_mul(320));
    let first_person = m.read_u32(camera.wrapping_add(0xc)) == Some(FIRST_PERSON_CAMERA)
        && m.read_f32(camera.wrapping_add(4)) == Some(0.0);
    if !first_person || header_kind != 0 {
        return false;
    }
    let identity = m
        .read_u32(PLAYER_IDENTITIES)
        .and_then(|t| m.read_u32(t.wrapping_add(player.wrapping_mul(4)).wrapping_add(0xc)));
    identity.is_some() && identity == pool_word(pool, body.wrapping_add(0x13c))
}

fn planes(camera: &Camera) -> [[f32; 4]; 6] {
    let m = camera.view_projection();
    std::array::from_fn(|i| {
        let mut p: [f32; 4] = std::array::from_fn(|j| match i {
            0 => m[j][3] + m[j][0],
            1 => m[j][3] - m[j][0],
            2 => m[j][3] + m[j][1],
            3 => m[j][3] - m[j][1],
            // Clip w is view depth. Using it directly avoids subtracting
            // nearly equal projection rows when far / near is large.
            4 => m[j][3] - if j == 3 { camera.near } else { 0.0 },
            _ => -m[j][3] + if j == 3 { camera.far } else { 0.0 },
        });
        let len = p[0].hypot(p[1]).hypot(p[2]);
        for x in &mut p {
            *x /= len;
        }
        p
    })
}

fn distance(p: [f32; 4], c: [f32; 3]) -> f32 {
    p[0] * c[0] + p[1] * c[1] + p[2] * c[2] + p[3]
}

/// A candidate: its row, and what its shadow draws with once ranked.
/// `T` gives its nodes: the game's pool view, a host's own nodes.
struct Candidate<T> {
    row: VisibleLight,
    fade: f32,
    draw: Option<Draw<T>>,
}

/// A candidate's lighting sample and where its shadow falls.
struct Draw<T> {
    nodes: T,
    definition: u32,
    sphere: ([f32; 3], f32),
    towards_light: [f32; 3],
    sample: f32,
}

/// Where a root's sphere `(c, r)` stands against a view's `planes`: how
/// far it lies past each, and whether it is inside them all; `None` past
/// any plane by more than a shadow reaches (`REACH`), or not a sphere.
fn standing(planes: &[[f32; 4]; 6], (c, r): ([f32; 3], f32)) -> Option<(bool, [f32; 6])> {
    if !r.is_finite() || r <= 0.0 || !c.iter().all(|x| x.is_finite()) {
        return None;
    }
    let gaps = planes.map(|p| -distance(p, c) - r);
    // In the frustum: no half space has the whole sphere outside it.
    let inside = !gaps.iter().any(|&g| g > 0.0);
    if gaps.iter().any(|&g| g > REACH) {
        return None;
    }
    Some((inside, gaps))
}

/// Whether a root outside the frustum (`gaps` past its planes) casts into
/// it: its sphere swept towards the light meets all six half spaces over
/// one common interval within `REACH`.
fn sweeps_in(planes: &[[f32; 4]; 6], gaps: [f32; 6], towards_light: [f32; 3]) -> bool {
    let (mut enter, mut exit) = (0f32, REACH);
    for (p, gap) in planes.iter().zip(gaps) {
        let speed = -distance([p[0], p[1], p[2], 0.0], towards_light);
        if speed > 0.0 {
            enter = enter.max(gap / speed);
        } else if speed < 0.0 {
            exit = exit.min(gap / speed);
        } else if gap > 0.0 {
            return false;
        }
    }
    enter <= exit
}

/// A root weighed for a view's list once its facts are known: its row
/// (fade the eligibility's, priority its projected size), and its draw
/// when its lighting `sample` (towards the light, strength) has one and
/// its shadow reaches the view. `None` for a root not in the list.
#[allow(clippy::too_many_arguments)]
fn weighed<T>(
    handle: u32, definition: u32, sphere: ([f32; 3], f32), (inside, gaps): (bool, [f32; 6]), planes: &[[f32; 4]; 6],
    facts: &Facts, local_owner: bool, (depth_row, pixel_scale): ([f32; 4], f32),
    sample: impl FnOnce() -> Option<([f32; 3], f32)>, nodes: T,
) -> Option<Candidate<T>> {
    let verdict = eligibility(facts);
    if !verdict.eligible {
        return None;
    }
    let (c, r) = sphere;
    let row = VisibleLight {
        local_owner: u8::from(local_owner),
        light: handle,
        root_owner: handle,
        weight: verdict.fade.to_bits(),
        priority: projected_size(c, r, depth_row, pixel_scale).to_bits(),
        ..VisibleLight::default()
    };
    let draw = sample()
        .filter(|&(towards_light, _)| inside || sweeps_in(planes, gaps, towards_light))
        .map(|(towards_light, strength)| Draw { nodes, definition, sphere, towards_light, sample: strength });
    // An offscreen root whose shadow does not reach the view is not in
    // the view's list at all.
    if !inside && draw.is_none() {
        return None;
    }
    Some(Candidate { row, fade: verdict.fade, draw })
}

/// The view's list from its candidates `found` (pool order, at most
/// `LIMIT`): merged into `ranking`'s history of view `view` and ranked
/// there unless `frozen`, then each ranked row with a draw at its
/// sample's strength times its fade and faded weight (`0x0003239c`,
/// `0x00032438`) above the draw threshold, posed by `nodes`.
fn ranked<T>(
    found: Vec<Candidate<T>>, ranking: &mut Ranking, view: usize, frozen: bool,
    nodes: impl Fn(&T) -> Option<Vec<frame_scene::NodeMatrix>>,
) -> Vec<NearbyCaster> {
    let rows: Vec<VisibleLight> = found.iter().map(|c| c.row).collect();
    ranking.frame = ranking.frame.wrapping_add(1);
    let frame = ranking.frame;
    let history = &mut ranking.views[view.min(3)];
    history::merge(history, &rows, frame);
    if !(history.count == 0 || frozen) {
        history::rank_and_fade(history.rows_mut(), frame, RANK_LIMIT, f32::from_bits(RANK_STEP));
    }
    let mut out = vec![];
    for row in history.rows() {
        let Some(c) = found.iter().find(|c| c.row.light == row.visible.light) else { continue };
        let Some(d) = &c.draw else { continue };
        let strength = d.sample * (c.fade * f32::from_bits(row.weight));
        if !(d.sample > 0.0 && strength > frame_scene::ObjectShadow::DRAW_THRESHOLD) {
            continue;
        }
        let Some(nodes) = nodes(&d.nodes) else { continue };
        out.push(NearbyCaster {
            handle: row.visible.light,
            definition: d.definition,
            sphere: d.sphere,
            nodes,
            towards_light: d.towards_light,
            strength,
        });
    }
    out
}

/// One root a host with no game offers a view's list (Studio's placed
/// objects): what [`extract`] reads of a pool object, fed from its tags.
#[derive(Clone, Debug, PartialEq)]
pub struct HostRoot {
    /// Its handle: the row's light and owner, the caster's handle.
    pub handle: u32,
    /// Its object definition (the caster model's key).
    pub definition: u32,
    /// Its world bounding sphere.
    pub sphere: ([f32; 3], f32),
    /// What `0x0003d7f0` weighs ([`eligibility`]): the definition's
    /// policy (`obje +0x18`) and its type as body and header kind; its
    /// detail is made here.
    pub facts: Facts,
    /// Its model's last LOD distance (`hlmt +0x28`, the count at `+0x24`),
    /// `f32::MAX` with every LOD drawn: the detail fade's.
    pub last_lod: f32,
    /// Its lighting sample: the direction towards its light and the
    /// strength (the light's `+0xc` negated and `+0x1c`); `None` casts no
    /// shadow.
    pub sample: Option<([f32; 3], f32)>,
    /// Its world node matrices.
    pub nodes: Vec<frame_scene::NodeMatrix>,
}

/// The ranked casters of `camera`'s view `view` from a host's `roots` (in
/// its order), as [`extract`] ranks the pool's: the same admission,
/// eligibility, ranking and draw threshold. The camera's own depth row
/// and vertical pixels per projection unit stand for the view globals;
/// no root is the view's own player.
pub fn host_casters(roots: &[HostRoot], camera: &Camera, ranking: &mut Ranking, view: usize) -> Vec<NearbyCaster> {
    let planes = planes(camera);
    let (f, p) = (camera.forward, camera.position);
    let depth_row = [f[0], f[1], f[2], -(f[0] * p[0] + f[1] * p[1] + f[2] * p[2])];
    let height = f32::from(camera.viewport[2].saturating_sub(camera.viewport[0])).max(1.0);
    let pixel_scale = height * 0.5 / (camera.fov * 0.5).tan();
    let mut found = vec![];
    for (i, root) in roots.iter().enumerate() {
        if root.facts.header_kind == objects::CREATURE {
            continue;
        }
        let Some(standing) = standing(&planes, root.sphere) else { continue };
        // The detail byte at the camera's distance (no distance scale).
        let (c, r) = root.sphere;
        let distance = (0..3).map(|k| (c[k] - p[k]).powi(2)).sum::<f32>().sqrt();
        let Some(detail) = fade_byte(detail_fade(distance, r, root.last_lod)) else { continue };
        let facts = Facts { detail, ..root.facts };
        let weigh = (depth_row, pixel_scale);
        found.extend(weighed(root.handle, root.definition, root.sphere, standing, &planes, &facts, false, weigh, || root.sample, i));
        if found.len() == LIMIT {
            break;
        }
    }
    ranked(found, ranking, view, false, |&i| Some(roots[i].nodes.clone()))
}

/// The lighting sample's direction towards the light and its strength;
/// `None` for no sample (`0x0003dc90` answers 0) or one without a
/// direction.
fn sample(m: &dyn GuestRead, pool: &dyn guest_layout::Mem, handle: u32, body: guest_layout::Object, flags: u32) -> Option<([f32; 3], f32)> {
    let sample = if flags & (1 << 24) != 0 {
        m.read_u32(DEFAULT_LIGHTING)
            .filter(|&p| p != 0)?
            .checked_add(0x1c)?
    } else {
        let lighting = objects::object_lighting(m, handle, body.render_state(pool).ok()?)?;
        if m.read_u32(lighting.checked_sub(objects::CACHE_LIGHTING)?)? >> 24 == 0 {
            return None;
        }
        lighting.checked_add(0x10)?
    };
    let f = |offset| m.read_f32(sample.checked_add(offset)?);
    let dir = [f(0xc)?, f(0x10)?, f(0x14)?];
    let len = dir[0].hypot(dir[1]).hypot(dir[2]);
    let strength = f(0x1c)?;
    if !len.is_finite() || len == 0.0 || !strength.is_finite() {
        return None;
    }
    // 0x32493 copies sample +0xc into the shadow camera's forward axis.
    // The receiver takes its negative in c[41] (0x48f85..0x48fb4).
    Some((dir.map(|x| -x / len), strength))
}

fn candidate<'a>(
    m: &dyn GuestRead,
    pool: &'a dyn guest_layout::Mem,
    view: sim_state::ObjectView<'a, dyn guest_layout::Mem + 'a>,
    planes: &[[f32; 4]; 6],
    g: &Globals,
) -> Option<Candidate<sim_state::ObjectView<'a, dyn guest_layout::Mem + 'a>>> {
    let header_kind = view.kind_byte().ok()?;
    if header_kind == objects::CREATURE {
        return None;
    }
    let handle = view.id().0;
    let body = view.body();
    let b = body.addr;
    if b == 0 || b.checked_add(0x2b4).is_none() {
        return None;
    }
    let sphere = view.bounding_sphere().ok()?;
    let (c, r) = (sphere.center, sphere.radius);
    let standing = standing(planes, (c, r))?;
    let flags = body.body_flags(pool).ok()?;
    if body.parent(pool).ok()?.raw() != u32::MAX {
        return None;
    }
    let definition = view.definition().ok()?.raw();
    let policy = m.read_u32(tag_data(m, definition)?.checked_add(0x18)?)? as u16 as i16;
    let body_kind = view.body_kind().ok()? as i8;
    let mut facts = Facts {
        hidden: flags & (1 << 16) != 0,
        policy,
        body_kind,
        header_kind,
        ..Facts::default()
    };
    let admitted = !facts.hidden && (policy == 2 || (policy == 0 && matches!(body_kind, 0 | 1)));
    if !admitted {
        return None;
    }
    // 0x0003d862..0x0003d8c1: the sphere's centre (0x00030c60's too) from
    // the camera, at the x87's double precision, scaled.
    let d = |k: usize| f64::from(c[k]) - f64::from(g.camera[k]);
    let camera_distance =
        (((d(2) * d(2) + d(1) * d(1)) + d(0) * d(0)).sqrt() * f64::from(g.distance_scale)) as f32;
    facts.detail = detail_byte(m, g, flags, definition, r, camera_distance)?;
    if body_kind == 0 {
        facts.depleted = body.damage_flags(pool).ok()? & guest_layout::object::DEPLETED != 0;
        if facts.depleted {
            let time = m.read_u32(GAME_TIME).filter(|&p| p != 0)?;
            let tick = m.read_u32(time.checked_add(8)?)?;
            facts.tick_seconds = m.read_f32(time.checked_add(4)?)?;
            facts.since = tick.wrapping_sub(pool_word(pool, b + 0xbc)?) as i32;
        }
    }
    if body_kind == 0 || matches!(header_kind & 31, 0 | 1) {
        facts.camouflage = f32::from_bits(pool_word(pool, b + 0x2b0)?);
    }
    let owner = local_owner(m, pool, g, header_kind, b);
    weighed(
        handle, definition, (c, r), standing, planes, &facts, owner, (g.depth_row, g.pixel_scale),
        || sample(m, pool, handle, body, flags), view,
    )
}

/// The ranked casters of game view `view` (a scene view index; histories
/// past the fourth share the fourth's, as retail's clamp does), merged
/// into `ranking` and ranked there.
pub fn extract(m: &dyn GuestRead, camera: &Camera, ranking: &mut Ranking, view: usize) -> Vec<NearbyCaster> {
    let Some(g) = Globals::read(m) else {
        logging::error_once!(target: "scene_extract", "object shadows: the view globals do not read; no object casts a shadow");
        return vec![];
    };
    let planes = planes(camera);
    let frozen = frozen(m);
    crate::guest::with_objects(m, |pool| {
        let Ok(objects) = sim_state::objects(pool) else { return vec![] };
        let mut found = vec![];
        for object in objects {
            let Ok(object) = object else { continue };
            if u32::from(object.id().index()) >= objects::MAX_SLOTS {
                break;
            }
            found.extend(candidate(m, pool, object, &planes, &g));
            if found.len() == LIMIT {
                break;
            }
        }
        ranked(found, ranking, view, frozen, |v| objects::read_nodes(pool, v.body()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::camera;
    use crate::testing::{BODIES, CACHE_DATA, HEADERS, Mem, camera_record, object, shadow_body, shadow_globals};

    fn extract_once(m: &Mem, cam: &Camera) -> Vec<NearbyCaster> {
        extract(m, cam, &mut Ranking::default(), 0)
    }

    #[test]
    fn seeded_pool_matches_the_axial_shadow_interval() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        shadow_globals(&mut m);
        let cam = camera::read(&m, 0x1000).unwrap();
        let h = object(&mut m, 0, 0, 1);
        shadow_body(&mut m, BODIES);
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(BODIES + 4, 1 << 24);
        m.w(BODIES + 0x14, u32::MAX);
        m.w(BODIES + 0xa8, 0);
        m.w(DEFAULT_LIGHTING, 0x4000);
        let sample = 0x401c;
        m.f(sample + 0x10, 0.0);
        m.f(sample + 0x14, 0.0);
        m.f(sample + 0x1c, 0.75);
        // A biped around the eye under an overhead light: its ground
        // receiver's upward normal gets c[41].z = +1 (0x48faf).
        m.w(HEADERS, h >> 16);
        m.f(sample + 0xc, 0.0);
        m.f(sample + 0x14, -2.0);
        let eye = extract_once(&m, &cam);
        assert_eq!(eye[0].handle, h);
        assert_eq!(eye[0].towards_light, [0.0, 0.0, 1.0]);
        assert_eq!(eye[0].strength, 0.75, "a new row at full fade draws at the sample's strength");
        m.f(sample + 0x14, 0.0);
        let mut seed = 1301u32;
        for _ in 0..256 {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let depth = (seed >> 8) as f32 / 16777216.0 * 24.0 - 16.0;
            let travel = if seed & 1 == 0 { 1.0 } else { -1.0 };
            m.f(sample + 0xc, travel);
            m.f(BODIES + 0x30, cam.position[0] + depth);
            // In front of the near plane the sphere is in view and casts;
            // behind it only a sweep towards the view within reach does.
            let in_view = depth + 0.5 >= cam.near;
            let expected = in_view || (travel > 0.0 && depth + 0.5 + REACH >= cam.near);
            let got = extract_once(&m, &cam);
            assert_eq!(
                got.first().map(|c| c.handle),
                expected.then_some(h),
                "depth {depth}"
            );
        }
        // Valid cache branch, then stale owner, creature and malformed pose.
        m.f(BODIES + 0x30, -1.0);
        m.w(BODIES + 4, 0);
        let record = CACHE_DATA + 7 * objects::CACHE_RECORD_SIZE;
        m.w(record, 1 << 24);
        for (off, val) in [(0xc, 1.0), (0x10, 0.0), (0x14, 0.0), (0x1c, 0.75)] {
            m.f(record + 0x54 + off, val);
        }
        assert_eq!(extract_once(&m, &cam).len(), 1);
        m.w(record + 4, h ^ 1);
        assert!(extract_once(&m, &cam).is_empty());
        m.w(record + 4, h);
        m.w(HEADERS, u32::from(objects::CREATURE) << 24 | h >> 16);
        assert!(extract_once(&m, &cam).is_empty());
        m.w(HEADERS, h >> 16);
        m.f(BODIES + 0x200, f32::NAN);
        assert!(extract_once(&m, &cam).is_empty());
    }

    /// A caster far to the side of the retail frustum, inside a wider
    /// camera's (the headset's cover holds both eyes): kept under the
    /// wide one, left out under the retail one.
    #[test]
    fn a_caster_outside_the_retail_frustum_but_inside_a_wider_one_is_kept() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        shadow_globals(&mut m);
        let retail = camera::read(&m, 0x1000).unwrap();
        let h = object(&mut m, 0, 0, 1);
        shadow_body(&mut m, BODIES);
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(BODIES + 4, 1 << 24);
        m.w(BODIES + 0x14, u32::MAX);
        m.w(BODIES + 0xa8, 0);
        m.w(DEFAULT_LIGHTING, 0x4000);
        let sample = 0x401c;
        m.f(sample + 0xc, -1.0);
        m.f(sample + 0x10, 0.0);
        m.f(sample + 0x14, 0.0);
        m.f(sample + 0x1c, 0.75);
        m.w(HEADERS, h >> 16);
        // Ahead of the camera and well off to its left.
        m.f(BODIES + 0x30, retail.position[0] + 10.0);
        m.f(BODIES + 0x34, retail.position[1] + 25.0);
        let wide = Camera { fov: 2.6, projection_xy: None, ..retail };
        let narrow = Camera { fov: 1.0, projection_xy: None, ..retail };
        assert!(extract_once(&m, &narrow).is_empty(), "outside the retail frustum and out of reach");
        assert_eq!(extract_once(&m, &wide).first().map(|c| c.handle), Some(h), "inside the wide one");
    }

    fn alive(policy: i16, kind: i8) -> Facts {
        Facts { policy, body_kind: kind, header_kind: kind as u8, detail: 255, tick_seconds: 1.0 / 30.0, ..Facts::default() }
    }

    /// `0x0003d7f0`'s admission (`0x0003d83e`..`0x0003d8e2`): body `+6`
    /// bit 0 clear; definition word `+0x18` 0 for bipeds and vehicles, 2
    /// for any type, other words none; the third answer is type 12.
    #[test]
    fn eligibility_follows_the_definitions_policy_and_the_hidden_bit() {
        assert!(eligibility(&alive(0, 0)).eligible, "a biped under policy 0");
        assert!(eligibility(&alive(0, 1)).eligible, "a vehicle under policy 0");
        assert!(!eligibility(&alive(0, 2)).eligible, "a weapon under policy 0");
        let weapon = eligibility(&alive(2, 2));
        assert_eq!((weapon.eligible, weapon.fade), (true, 1.0), "a weapon under policy 2, at 255/255");
        assert!(!eligibility(&alive(1, 0)).eligible, "policy 1 admits none");
        assert!(!eligibility(&alive(3, 0)).eligible, "nor policy 3");
        let hidden = eligibility(&Facts { hidden: true, ..alive(2, 2) });
        assert_eq!((hidden.eligible, hidden.fade), (false, 0.0));
        let creature = eligibility(&Facts { header_kind: 12, ..alive(2, 12) });
        assert!(creature.eligible && creature.creature);
        assert!(!eligibility(&alive(2, 2)).creature);
    }

    /// The fade is `0x0004baf0`'s detail byte times 1/255 (`0x0045dbb4`,
    /// `0x3b808081`), and a byte of 0 is not eligible (`0x0003d96b`).
    #[test]
    fn the_fade_is_the_detail_byte_over_255() {
        let at = |detail| eligibility(&Facts { detail, ..alive(2, 2) });
        assert_eq!(at(255).fade, 1.0);
        assert_eq!(at(128).fade, 128.0 * f32::from_bits(0x3b80_8081));
        assert_eq!(at(128).fade.to_bits(), 0x3f00_8081, "128/255 in single precision");
        assert!(!at(0).eligible);
        assert_eq!(at(0).fade, 0.0);
    }

    /// A depleted biped (`+0x10a` bit 2): `1 - (ticks · seconds − 2)`
    /// (`0x0003d990`..`0x0003d9f6`) replaces the distance fade; full for
    /// two seconds past the tick at `+0xbc`, gone at three.
    #[test]
    fn a_dead_bipeds_shadow_holds_two_seconds_then_fades_over_one() {
        let dead = |since, detail| eligibility(&Facts { depleted: true, since, detail, ..alive(0, 0) });
        assert_eq!((dead(30, 255).eligible, dead(30, 255).fade), (true, 1.0), "clamped to one");
        assert_eq!((dead(60, 255).eligible, dead(60, 255).fade), (true, 1.0), "two seconds");
        let half = dead(75, 255);
        assert!(half.eligible);
        assert!((half.fade - 0.5).abs() < 1e-6, "{}", half.fade);
        assert_eq!(dead(75, 128).fade, half.fade, "the distance fade is replaced, not scaled");
        assert!(!dead(90, 255).eligible, "three seconds: a fade of zero");
        let past = dead(100, 255);
        assert_eq!((past.eligible, past.fade), (false, 0.0), "pinned to zero");
        assert!(!dead(30, 0).eligible, "the distance fade still gates first");
        let vehicle = eligibility(&Facts { depleted: true, since: 100, ..alive(0, 1) });
        assert_eq!((vehicle.eligible, vehicle.fade), (true, 1.0), "only a biped's body fades");
    }

    /// Camouflage (unit `+0x2b0`): a biped's level within `[0, 1]` scales
    /// the fade twice (`0x0003da3b` and `0x0003dac7`), a vehicle's once, a
    /// level above one only through the second pin.
    #[test]
    fn camouflage_scales_a_units_fade() {
        let camo = |kind, camouflage| eligibility(&Facts { camouflage, ..alive(0, kind) });
        assert_eq!(camo(0, 0.25).fade, 0.75 * 0.75);
        assert_eq!(camo(1, 0.25).fade, 0.75);
        assert_eq!((camo(0, 1.0).eligible, camo(0, 1.0).fade), (false, 0.0));
        let over = camo(0, 1.5);
        assert_eq!((over.eligible, over.fade), (false, 0.0), "pinned to one by the second");
        let weapon = eligibility(&Facts { camouflage: 0.5, ..alive(2, 2) });
        assert_eq!(weapon.fade, 1.0, "not a unit: no camouflage");
    }

    /// `0x000334ba`..`0x00033549`: 2 · pixel scale · radius / |depth|,
    /// the depth at least 0.1 (`0x0045dc68`).
    #[test]
    fn a_rows_priority_is_its_projected_size() {
        let row = [1.0, 0.0, 0.0, -2.0];
        assert_eq!(projected_size([12.0, 5.0, 5.0], 0.5, row, 400.0), 2.0 * 400.0 * 0.5 / 10.0);
        assert_eq!(projected_size([-8.0, 0.0, 0.0], 0.5, row, 400.0), 40.0, "behind: its absolute depth");
        assert_eq!(projected_size([2.0, 0.0, 0.0], 0.5, row, 400.0), (400.0 / f32::from_bits(0x3dcc_cccd)) * 0.5 * 2.0, "at the eye: the floor");
    }

    fn row(handle: u32, priority: f32, fade: f32, local: bool) -> VisibleLight {
        VisibleLight {
            local_owner: u8::from(local),
            light: handle,
            root_owner: handle,
            weight: fade.to_bits(),
            priority: priority.to_bits(),
            ..VisibleLight::default()
        }
    }

    /// The object rows ranked as `0x000335ad` asks: the view's own player
    /// first, then the three largest; each row enters at its eligibility
    /// fade; a row out of the first four fades out by 0.005 more each
    /// frame (0.995, 0.985, 0.97).
    #[test]
    fn the_four_largest_rows_keep_their_shadow_and_the_rest_fade_out() {
        let step = f32::from_bits(RANK_STEP);
        assert_eq!(step, 0.005f32);
        let mut h = History::default();
        let mut rows: Vec<VisibleLight> = (1..=5).map(|i| row(i, i as f32, 1.0, false)).collect();
        rows.push(row(9, 0.5, 0.8, true));
        history::merge(&mut h, &rows, 1);
        history::rank_and_fade(h.rows_mut(), 1, RANK_LIMIT, step);
        let order: Vec<u32> = h.rows().iter().map(|r| r.visible.light).collect();
        assert_eq!(order, [9, 5, 4, 3, 2, 1], "the player, then by projected size");
        let weight = |h: &History, light: u32| f32::from_bits(h.rows().iter().find(|r| r.visible.light == light).unwrap().weight);
        assert_eq!(weight(&h, 9), 0.8, "a row enters at its fade");
        assert_eq!(weight(&h, 2), 1.0 - step, "the fifth fades out");
        assert_eq!(weight(&h, 1), 1.0 - step);
        for frame in 2..=3 {
            history::merge(&mut h, &rows, frame);
            history::rank_and_fade(h.rows_mut(), frame, RANK_LIMIT, step);
        }
        assert_eq!(weight(&h, 1), ((1.0 - step) - 2.0 * step) - 3.0 * step, "the step grows each frame");
        assert_eq!(weight(&h, 3), 1.0);
        // Row 1 grows past the rest: back among the four, its rate turns
        // by one step a frame (0x0004ac30 keeps the rate), so it still
        // falls this frame, more slowly.
        rows[0] = row(1, 10.0, 1.0, false);
        let before = weight(&h, 1);
        let rate = f32::from_bits(h.rows().iter().find(|r| r.visible.light == 1).unwrap().rate);
        history::merge(&mut h, &rows, 4);
        history::rank_and_fade(h.rows_mut(), 4, RANK_LIMIT, step);
        assert_eq!(weight(&h, 1), before + (rate + step));
        assert_eq!(weight(&h, 3), 1.0 - step, "and the fourth largest now fades out");
    }

    /// Two frames of [`extract`] on one ranking: a fifth caster smaller
    /// than four others fades from its first frame, faster the next.
    #[test]
    fn the_smallest_of_five_casters_fades_out() {
        let mut m = Mem::default();
        camera_record(&mut m, 0x1000);
        shadow_globals(&mut m);
        let cam = camera::read(&m, 0x1000).unwrap();
        m.w(TAG_INSTANCES, 0x2000);
        m.w(0x2008, 0x3000);
        m.w(0x3018, 2);
        m.w(DEFAULT_LIGHTING, 0x4000);
        for (k, v) in [(0xc, 0.0), (0x10, 0.0), (0x14, -1.0), (0x1c, 0.75)] {
            m.f(0x401c + k, v);
        }
        let mut handles = vec![];
        for slot in 0..5 {
            let h = object(&mut m, slot, 0, 1);
            let body = BODIES + 0x1000 * slot;
            shadow_body(&mut m, body);
            m.w(body + 4, 1 << 24);
            m.w(body + 0x14, u32::MAX);
            m.w(body + 0xa8, 2 << 16);
            m.w(HEADERS + 0xc * slot, 0x0200_0000 | h >> 16);
            // In front of the camera, slot 4 the smallest.
            m.f(body + 0x30, cam.position[0] + 6.0);
            m.f(body + 0x3c, if slot == 4 { 0.1 } else { 0.5 });
            handles.push(h);
        }
        let mut ranking = Ranking::default();
        let first = extract(&m, &cam, &mut ranking, 0);
        assert_eq!(first.len(), 5);
        let small = first.iter().find(|c| c.handle == handles[4]).unwrap();
        assert_eq!(small.strength, 0.75 * (1.0 - 0.005), "it fades out at once");
        let second = extract(&m, &cam, &mut ranking, 0);
        let small = second.iter().find(|c| c.handle == handles[4]).unwrap();
        assert_eq!(small.strength, 0.75 * ((1.0 - 0.005) - 0.01));
        let big = second.iter().find(|c| c.handle == handles[0]).unwrap();
        assert_eq!(big.strength, 0.75);
        assert_eq!(ranking.history(0).count, 5);
        assert_eq!(ranking.history(7).count, 0, "another view's history is its own");
    }

    /// A host's roots go through the pool's own list: a scenery root of
    /// policy 2 in view casts at its sample's strength, one of policy 0
    /// (bipeds and vehicles only) or with no sample does not, one past
    /// the reach is not in the list, and of six the ranking fades out
    /// all but four (the limit), the smallest first.
    #[test]
    fn a_hosts_roots_are_ranked_as_the_pools() {
        let cam = Camera {
            position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.2, projection_xy: None,
            viewport: [0, 0, 480, 640], near: 0.1, far: 500.0,
        };
        let scenery = Facts { policy: 2, body_kind: 6, header_kind: 6, ..Facts::default() };
        let root = |handle: u32, centre: [f32; 3], radius: f32| HostRoot {
            handle, definition: 0xe000_0000 | handle, sphere: (centre, radius), facts: scenery,
            last_lod: f32::MAX, sample: Some(([0.0, 0.0, 1.0], 1.0)), nodes: vec![frame_scene::NodeMatrix::from_words(&[0.0; 13])],
        };
        let one = host_casters(&[root(1, [6.0, 0.0, 0.0], 0.5)], &cam, &mut Ranking::default(), 0);
        assert_eq!((one.len(), one[0].handle, one[0].strength), (1, 1, 1.0));
        assert_eq!(one[0].towards_light, [0.0, 0.0, 1.0]);
        let biped_only = HostRoot { facts: Facts { policy: 0, ..scenery }, ..root(2, [6.0, 0.0, 0.0], 0.5) };
        let unlit = HostRoot { sample: None, ..root(3, [6.0, 0.0, 0.0], 0.5) };
        let behind = root(4, [-40.0, 0.0, 0.0], 0.5);
        assert!(host_casters(&[biped_only, unlit, behind], &cam, &mut Ranking::default(), 0).is_empty());
        let six: Vec<HostRoot> = (0..6).map(|i| root(10 + i, [6.0, i as f32 - 2.5, 0.0], 0.5 - 0.05 * i as f32)).collect();
        let mut ranking = Ranking::default();
        let first = host_casters(&six, &cam, &mut ranking, 0);
        assert_eq!(first.len(), 6);
        let mut fading: Vec<u32> = first.iter().filter(|c| c.strength < 1.0).map(|c| c.handle).collect();
        fading.sort_unstable();
        assert_eq!(fading, vec![14, 15], "the two smallest fade out");
    }
}
