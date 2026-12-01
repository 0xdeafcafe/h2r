//! A speaking unit's display-only pose: `0x000bd7ca..0x000bd907` of the
//! pose request `0x000bd610` (docs/rewrites/native-render/objects/native-objects.md, "Object
//! setup").
//!
//! When the unit's dialogue state (body `+i16 [+0x33e]`) passes
//! `0x0010db60` or `0x0010edd0`, retail copies the node records and
//! matrices to `0x4dc2f0` and `0x4d8f20`, blends the 13 channels
//! (`0x0010ec00`) and then the facial frames (`0x0010e530`) over the record
//! copy, rebuilds the matrices of the masked nodes (`0x000bd897`) and draws
//! the copy. The sim's records and matrices are never written, so the
//! result lives only on the setup's staged overlay.
//!
//! | Step | Retail | Here |
//! |---|---|---|
//! | start a channel on the stack | `0x001c6470` | [`start`] |
//! | the clip's graph and element | `0x001daea0`, `0x001dd7c0` | [`element`] |
//! | its resource data | `0x001dd7c0` into `0x001237e0` | [`data`] |
//! | set the frame | `0x001c6560` | [`set_frame`] |
//! | sample over the records | `0x001c6f60`, `0x00279d80`, `0x002798a0` | [`sample`] and [`Kernel`] |
//! | the remap | `0x001daff0` | [`remap`] |
//! | the nodes the clip touches | `0x001ddb40`, `0x0020adf0` | [`view`], [`mark`] |
//! | rebuild the masked nodes | `0x001421f0`, `0x00142a60` | [`rebuild`] (`sim_anim::build_matrices_guest`) |
//!
//! The graph preloads (`0x001dd9d0`) these calls make are cache requests,
//! not pose changes, and are not repeated. The frame setter's event bits
//! (`0x001c69b0`, channel `+0x16`) are never read by the sampler and are
//! not kept.

use std::cmp::Ordering;

use engine::sim_anim::{self as anim, StreamCall};
use sim_anim::{Constants, Record, kernel};
use sim_core::det::{self, Fp};
use sim_core::math::NodeMatrix;

use super::palette::state_block;
use super::staged::Staged;
use super::*;

/// The record and matrix copies retail draws (`0x000bd80d`, `0x000bd82d`).
pub(super) const RECORDS: u32 = 0x004d_c2f0;
pub(super) const MATRICES: u32 = 0x004d_8f20;
/// The live game's MXCSR, every exception masked.
const MXCSR: u32 = anim::facial::MXCSR;
/// `[0x45dbdc]`: the fade floor, the frame clamp's margin and the pose
/// cutoff before it is initialised.
const EPSILON: u32 = 0x0045_dbdc;
/// `[0x45dbd8]`: 0.
const FLOOR: u32 = 0x0045_dbd8;
/// `[0x45dc0c]`: a channel's frame step.
const STEP: u32 = 0x0045_dc0c;
/// `[0x547648]`: a facial value byte to a weight.
const FACIAL_SCALE: u32 = 0x0054_7648;
/// `[0x54764c]`: a channel level byte to a weight.
const CHANNEL_SCALE: u32 = 0x0054_764c;
/// `[0x45dc20]` and `[0x45dc64]`: the transition's weight per phase, down
/// from phase 3 and up to it.
const RAMP_DOWN: u32 = 0x0045_dc20;
const RAMP_UP: u32 = 0x0045_dc64;
/// The transition pose's frame, 17.0 (`0x0010e875`).
const TRANSITION_FRAME: u32 = 0x4188_0000;
/// The transition clip needs more frames than this (`0x0010e83c`).
const TRANSITION_FRAMES: i16 = 0x11;
/// `0x001421f0`'s cutoff: initialised when `[0x55ebb4]` bit 0 is set.
const POSE_INIT_FLAGS: u32 = 0x0055_ebb4;
const POSE_NORM_THRESHOLD: u32 = 0x0055_ebb0;
const SIGNS: u32 = 0x0045_3750;
/// The animation resource entries (`[0x4e3b48] + 0x44`, 16 bytes each),
/// the cache (`[0x4e3b54]`) and its base (`[0x4e3b50]`), as `0x001237e0`
/// reads them.
const RESOURCE_ENTRIES: u32 = 0x004e_3b48;
const ANIMATION_CACHE: u32 = 0x004e_3b54;
const ANIMATION_BASE: u32 = 0x004e_3b50;
/// The dialogue state's channels (`+0x6e`) and facial tracks (`+0x44`
/// frames, `+0x50` values).
const CHANNELS: u32 = 13;
const TRACKS: u32 = 12;
/// Records the 256-bit node mask (`[esp+0x3c]`, from hlmt `+0xa4`) covers.
const MASK_NODES: u32 = 256;

fn refuse<T>(why: PaletteRefusal) -> Result<T> {
    Err(Refusal::Palette(why))
}

/// A clip whose resource the animation cache does not hold is left out of
/// the blend and the unit draws without it. Retail's get (`0x001237e0`)
/// loads the resource and waits; the render never loads or waits
/// (docs/rewrites/sim-bridge/sim-render-split.md), and the tick end
/// requests these clips (`engine::tick_poses::preload_overlays`), so the
/// clip is in once its read lands. Any other refusal stands.
fn not_resident(why: Refusal) -> Result<()> {
    match why {
        Refusal::Palette(PaletteRefusal::OverlayUnresident { .. }) => Ok(()),
        other => Err(other),
    }
}

/// `0x000bd7ff..0x000bd907` for the unit at `body`: the overlaid records
/// and matrices staged at [`RECORDS`] and [`MATRICES`], and the matrices'
/// address for the palette. `pose` is the body's node matrices.
pub(super) fn apply(
    m: &mut Staged<'_>,
    sampler: &mut impl Sampler,
    body: u32,
    model: u32,
    hlmt: u32,
    pose: u32,
) -> Result<u32> {
    // `movsx` the block size at `+0x110`, then `shr 5`.
    let size = m.u16(at(body, 0x110)?)? as i16;
    let count = (i32::from(size) as u32) >> 5;
    let nodes = m.u32(at(model, 0x48)?)?;
    if count == 0 || count > MASK_NODES || count < nodes {
        return refuse(PaletteRefusal::OverlayRecords { size, nodes });
    }
    let records_at = state_block(m, body, 0x112)?;
    let bytes = m.bytes(records_at, 32 * count as usize)?;
    let mut records: Vec<Record> = bytes
        .chunks_exact(32)
        .map(|r| {
            std::array::from_fn(|k| u32::from_le_bytes(r[4 * k..4 * k + 4].try_into().unwrap()))
        })
        .collect();
    let bytes = m.bytes(pose, 0x34 * count as usize)?;
    let mut matrices: Vec<NodeMatrix> = bytes
        .chunks_exact(0x34)
        .map(|b| NodeMatrix::from_bytes(b.try_into().unwrap()))
        .collect();
    let mut mask = [0u8; 32];
    mask.copy_from_slice(&m.bytes(at(hlmt, 0xa4)?, 32)?);

    let state = state_block(m, body, 0x33e)?;
    let manager = state_block(m, body, 0x12a)?;
    let mut fp = Fp::guest(MXCSR);
    let mut unit = Unit {
        sampler,
        fp: &mut fp,
        state,
        graph: m.u32(at(manager, 0x68)?)?,
        cap: count,
        records: &mut records,
        mask: &mut mask,
    };
    unit.channels(m).or_else(not_resident)?;
    unit.facial(m).or_else(not_resident)?;
    if !fp.exact() {
        return refuse(PaletteRefusal::OverlayRebuild);
    }
    rebuild(m, model, &records, &mask, &mut matrices)?;

    let bytes: Vec<u8> = records
        .iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    m.write(RECORDS, &bytes)?;
    let bytes: Vec<u8> = matrices.iter().flat_map(NodeMatrix::to_bytes).collect();
    m.write(MATRICES, &bytes)?;
    Ok(MATRICES)
}

/// One `0x002798a0` evaluation over the record copy.
pub(super) trait Sampler {
    fn sample(
        &mut self,
        m: &mut Staged<'_>,
        call: StreamCall,
        records: &mut [Record],
    ) -> Result<()>;
}

/// The animation kernel, through `engine::sim_anim::evaluate` and the
/// shared clip store: the fields each record took are written back as
/// `0x002798a0`'s evaluators store them.
pub(super) struct Kernel;

impl Sampler for Kernel {
    fn sample(
        &mut self,
        m: &mut Staged<'_>,
        call: StreamCall,
        records: &mut [Record],
    ) -> Result<()> {
        let read = anim::Reader(&*m);
        let sampled = anim::evaluate(&call, &read, &anim::STORE, |live, _| {
            records
                .get(..live)
                .map(<[Record]>::to_vec)
                .ok_or(anim::Decline::Records)
        })
        .map_err(|decline| {
            Refusal::Palette(PaletteRefusal::OverlaySample {
                element: call.element,
                decline,
            })
        })?;
        let Ok(sampled) = sampled else {
            // Inactive: a weight at or below the cutoff writes nothing.
            return Ok(());
        };
        for ((record, taken), &bits) in records
            .iter_mut()
            .zip(&sampled.records)
            .zip(&sampled.written)
        {
            if bits & kernel::ROTATION != 0 {
                record[..4].copy_from_slice(&taken[..4]);
            }
            if bits & kernel::TRANSLATION != 0 {
                record[4..7].copy_from_slice(&taken[4..7]);
            }
            if bits & kernel::SCALE != 0 {
                record[7] = taken[7];
            }
        }
        Ok(())
    }
}

/// The unit's overlay inputs, shared by `0x0010ec00` and `0x0010e530`.
struct Unit<'a, S> {
    sampler: &'a mut S,
    fp: &'a mut Fp,
    /// The dialogue state.
    state: u32,
    /// The animation manager's graph (manager `+0x68`, a `jmad` datum).
    graph: u32,
    /// The record count, the sampler's node cap.
    cap: u32,
    records: &'a mut [Record],
    mask: &'a mut [u8; 32],
}

impl<S: Sampler> Unit<'_, S> {
    /// `0x0010ec00`: each of the 13 channels at state `+0x6e` with a level
    /// samples the clip at state `+0x5c` at frame `2i + [+0x40]`, weighted
    /// by the level times `[0x54764c]`.
    fn channels(&mut self, m: &mut Staged<'_>) -> Result<()> {
        let clip = m.u32(at(self.state, 0x5c)?)?;
        let Some(mut channel) = start(m, self.graph, 0x40, clip)? else {
            return Ok(());
        };
        let graph = definition(m, self.graph)?;
        let (_, element) = element(m, graph, clip)?;
        let step = m.u32(STEP)?;
        let floor = m.u32(FLOOR)?;
        let scale = m.f32(CHANNEL_SCALE)?;
        let mut any = false;
        for i in 0..CHANNELS {
            let fade = m.u32(at(self.state, 0x40)?)?;
            let scaled = self.fp.mul(det::from_int(i as i32), step);
            let frame = self.fp.add(scaled, fade);
            // `comiss frame, [0x45dbd8]`, `jb`: below 0 or unordered skips.
            if !matches!(
                self.fp.comiss(frame, floor),
                Some(Ordering::Greater | Ordering::Equal)
            ) {
                continue;
            }
            // `comiss frames, frame`, `jbe`: the clip must run past it.
            let frames = det::from_int(i32::from(m.u16(at(element, 0x14)?)? as i16));
            if self.fp.comiss(frames, frame) != Some(Ordering::Greater) {
                continue;
            }
            let level = m.u8(at(self.state, 0x6e + i)?)?;
            if level == 0 {
                continue;
            }
            // `fild` the level, `fmul` the single, `fstp` a single: the
            // product of an 8-bit integer and a single is exact in the
            // x87's 53 bits, so this is the one rounding `fstp` makes.
            let weight = ((f64::from(level) * f64::from(scale)) as f32).to_bits();
            set_frame(self.fp, m, &mut channel, element, frame)?;
            self.sample(m, &channel, element, weight)?;
            any = true;
        }
        if any {
            let (_, view) = view(m, graph, channel.clip)?;
            mark(m, &view, self.mask)?;
        }
        Ok(())
    }

    /// `0x0010e530`. With the fade (state `+0x40`) above `[0x45dbdc]`: the
    /// clip at `+0x30` at frame 0, weighted by the fade, then each of the 12
    /// facial tracks of the clip at `+0x34` at its frame (`+0x44`, i8) and
    /// weighted by its value (`+0x50`, i8) times `[0x547648]` times the
    /// fade. With the fade exactly 0: the transition pose.
    fn facial(&mut self, m: &mut Staged<'_>) -> Result<()> {
        let fade = m.u32(at(self.state, 0x40)?)?;
        let epsilon = m.u32(EPSILON)?;
        // `comiss fade, [0x45dbdc]`, `jbe`.
        if self.fp.comiss(fade, epsilon) != Some(Ordering::Greater) {
            return self.transition(m, fade);
        }
        let base = m.u32(at(self.state, 0x30)?)?;
        if let Some(mut channel) = start(m, self.graph, 0, base)? {
            let graph = definition(m, self.graph)?;
            let (_, element) = element(m, graph, base)?;
            set_frame(self.fp, m, &mut channel, element, 0)?;
            self.sample(m, &channel, element, fade)?;
            let (_, view) = view(m, graph, channel.clip)?;
            mark(m, &view, self.mask)?;
        }

        let tracks = m.u32(at(self.state, 0x34)?)?;
        let Some(mut channel) = start(m, self.graph, 0, tracks)? else {
            return Ok(());
        };
        let graph = definition(m, self.graph)?;
        let (_, element) = element(m, graph, tracks)?;
        let scale = m.u32(FACIAL_SCALE)?;
        let mut any = false;
        for t in 0..TRACKS {
            let value = m.u8(at(self.state, 0x50 + t)?)? as i8;
            let frame = m.u8(at(self.state, 0x44 + t)?)? as i8;
            let scaled = self.fp.mul(det::from_int(i32::from(value)), scale);
            let weight = self.fp.mul(scaled, fade);
            let frames = i32::from(m.u16(at(element, 0x14)?)? as i16);
            if i32::from(frame) >= frames {
                continue;
            }
            // `fabs`, then `fcomip` against `[0x45dbdc]`: `ja` skips a
            // weight the floor exceeds; an unordered compare samples.
            if f32::from_bits(epsilon) > f32::from_bits(weight).abs() {
                continue;
            }
            set_frame(
                self.fp,
                m,
                &mut channel,
                element,
                det::from_int(i32::from(frame)),
            )?;
            self.sample(m, &channel, element, weight)?;
            any = true;
        }
        if any {
            let (_, view) = view(m, graph, channel.clip)?;
            mark(m, &view, self.mask)?;
        }
        Ok(())
    }

    /// `0x0010e77b..0x0010e8cd`. `ucomiss fade, [0x45dbd8]`, `jnp`: any
    /// fade but 0 only preloads. At 0, a sequence on (`+0x36`) in phase
    /// `+2` 1 to 6 samples the clip at `+0x34` at frame 17, weighted up to
    /// phase 3 and down after it.
    fn transition(&mut self, m: &mut Staged<'_>, fade: u32) -> Result<()> {
        let floor = m.u32(FLOOR)?;
        if self.fp.ucomiss(fade, floor) != Some(Ordering::Equal)
            || m.u16(at(self.state, 0x36)?)? == u16::MAX
        {
            return Ok(());
        }
        let phase = m.u8(at(self.state, 2)?)?;
        if phase == 0 || phase >= 7 {
            return Ok(());
        }
        // `0x001cb490` into `0x001cb410` with no flags: `0x001c6470`.
        let clip = m.u32(at(self.state, 0x34)?)?;
        let Some(mut channel) = start(m, self.graph, 0, clip)? else {
            return Ok(());
        };
        let graph = definition(m, self.graph)?;
        let (_, element) = element(m, graph, clip)?;
        if (m.u16(at(element, 0x14)?)? as i16) <= TRANSITION_FRAMES {
            return Ok(());
        }
        let weight = if phase >= 3 {
            let ramp = m.u32(RAMP_DOWN)?;
            self.fp.mul(det::from_int(7 - i32::from(phase)), ramp)
        } else {
            let ramp = m.u32(RAMP_UP)?;
            self.fp.mul(det::from_int(i32::from(phase)), ramp)
        };
        set_frame(self.fp, m, &mut channel, element, TRANSITION_FRAME)?;
        self.sample(m, &channel, element, weight)?;
        // `0x001c7380`: the same view as `0x001ddb40`.
        let (_, view) = view(m, graph, channel.clip)?;
        mark(m, &view, self.mask)
    }

    fn sample(
        &mut self,
        m: &mut Staged<'_>,
        channel: &Channel,
        element: u32,
        weight: u32,
    ) -> Result<()> {
        sample(
            m,
            self.sampler,
            self.fp,
            channel,
            element,
            weight,
            self.cap,
            self.records,
        )
    }
}

/// A channel as `0x001c6470` starts it on the caller's stack: the fields
/// the frame setter and the sampler read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Channel {
    /// `+0`: the graph, a `jmad` datum.
    graph: u32,
    /// `+4`: the clip, `i16` inheritance index (-1 the channel's graph)
    /// then `i16` element index.
    clip: u32,
    /// `+0x10`: the preload byte, flags bit 15 as 2.
    preload: u8,
    /// `+0x12`.
    flags: u16,
    /// `+0x18`: the rate, `[0x45dbc0]`.
    rate: u32,
    /// `+0x1c`: the frame.
    frame: u32,
}

/// `0x001c6470(ecx graph, edx flags, clip, -1, -1, -1, -1)`: none for no
/// graph or no element.
fn start(m: &dyn GuestMemory, graph: u32, flags: u16, clip: u32) -> Result<Option<Channel>> {
    if graph == NONE || clip >> 16 == 0xffff {
        return Ok(None);
    }
    Ok(Some(Channel {
        graph,
        clip,
        preload: ((u32::from(flags) >> 14) & 2) as u8,
        flags,
        rate: m.u32(ONE)?,
        frame: 0,
    }))
}

/// A tag datum's definition through the tag entries, by index only, as
/// the animation code reads it.
fn definition(m: &dyn GuestMemory, datum: u32) -> Result<u32> {
    Ok(m.u32(at(ptr(m, TAGS)?, (datum & 0xffff) * 16 + 8)?)?)
}

/// `0x001daea0` (and `0x001dd7c0`'s first half): the clip's graph and its
/// element. A clip retail would read through a missing graph, an index
/// outside the inheritance list or the element block, refuses.
fn element(m: &dyn GuestMemory, graph: u32, clip: u32) -> Result<(u32, u32)> {
    let index = (clip >> 16) as u16 as i16;
    let inherited = clip as u16;
    let unreadable = PaletteRefusal::OverlayClip { clip };
    let owner = if inherited == u16::MAX {
        graph
    } else {
        let i = inherited as i16;
        if i < 0 || i32::from(i) >= m.i32(at(graph, 0x4c)?)? {
            return refuse(unreadable);
        }
        let entry = at(ptr(m, at(graph, 0x50)?)?, (i as u32) << 5)?;
        let handle = m.u32(at(entry, 4)?)?;
        if handle == NONE {
            return refuse(unreadable);
        }
        definition(m, handle)?
    };
    if owner == 0 || index < 0 || i32::from(index) >= m.i32(at(owner, 0x2c)?)? {
        return refuse(unreadable);
    }
    Ok((owner, at(ptr(m, at(owner, 0x30)?)?, index as u32 * 0x6c)?))
}

/// `0x001dd7c0`'s second half: an internal element's data at `+0x38`, an
/// external one's in the animation cache (`0x001237e0`, resident branch),
/// which stamps the entry's use. A resource with no cache entry, or one
/// whose read is still outstanding, refuses: retail loads it and waits.
fn data(m: &mut Staged<'_>, graph: u32, element: u32, clip: u32) -> Result<u32> {
    if m.u8(at(element, 0x16)?)? & 0x10 == 0 {
        return Ok(m.u32(at(element, 0x38)?)?);
    }
    let unresident = PaletteRefusal::OverlayUnresident { clip };
    let index = m.u32(at(element, 0x24)?)?;
    let record = at(
        ptr(m, at(graph, 0xb0)?)?,
        index.checked_mul(0x14).ok_or(Refusal::Layout)?,
    )?;
    let handle = m.u32(at(record, 0xc)?)?;
    if handle == NONE {
        return refuse(unresident);
    }
    let slot = handle & 0xffff;
    // `0x001237a0`: a finished read is retired; an outstanding one waits.
    let entries = ptr(m, at(ptr(m, RESOURCE_ENTRIES)?, 0x44)?)?;
    let entry = at(entries, slot * 16)?;
    if m.u32(at(entry, 8)?)? != NONE {
        if m.u8(at(entry, 4)?)? == 0 {
            return refuse(unresident);
        }
        m.set_u32(at(entry, 8)?, NONE)?;
    }
    let cache = ptr(m, ANIMATION_CACHE)?;
    let slots = ptr(m, at(ptr(m, at(cache, 0x64)?)?, 0x44)?)?;
    let cached = at(slots, slot * 24)?;
    let stamp = m.u32(at(cache, 0x38)?)?;
    m.set_u32(at(cached, 0x14)?, stamp)?;
    let shift = m.u32(at(cache, 0x34)?)? & 31;
    let base = m.u32(ANIMATION_BASE)?;
    let offset = m.u32(at(element, 0x28)?)?;
    Ok((m.u32(at(cached, 8)?)? << shift)
        .wrapping_add(base)
        .wrapping_add(offset))
}

/// The 12-byte view `0x001ddb40` builds: data, data sizes, node count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct View {
    data: u32,
    sizes: u32,
    nodes: u8,
}

fn view(m: &mut Staged<'_>, graph: u32, clip: u32) -> Result<(u32, View)> {
    let (owner, element) = element(m, graph, clip)?;
    let data = data(m, owner, element, clip)?;
    Ok((
        element,
        View {
            data,
            sizes: at(element, 0x3c)?,
            nodes: m.u8(at(element, 0x13)?)?,
        },
    ))
}

/// `0x0020adf0`: the nodes the clip's flag arrays name join the mask. Each
/// array holds a third of the bytes at sizes `+1` (the animated stream's,
/// after `+0` bytes) or `+0` (the static stream's, when it has data); a
/// node's bit is set when any of its three arrays has it.
fn mark(m: &dyn GuestMemory, view: &View, mask: &mut [u8; 32]) -> Result<()> {
    let sizes = view.sizes;
    let first = m.u8(sizes)? as i8;
    let animated = m.u8(at(sizes, 1)?)? as i8;
    let static_len = m.u16(at(sizes, 6)?)? as i16;
    let animated_len = m.u32(at(sizes, 0xc)?)?;
    let flags = view
        .data
        .wrapping_add(i32::from(static_len) as u32)
        .wrapping_add(animated_len);
    let mut or = |base: u32, bytes: i8| -> Result<()> {
        let n = i32::from(bytes) / 3;
        if n > 32 {
            return refuse(PaletteRefusal::OverlayMask { bytes: n });
        }
        let n = n.max(0) as u32;
        for i in 0..n {
            let byte = m.u8(base.wrapping_add(i))?
                | m.u8(base.wrapping_add(n + i))?
                | m.u8(base.wrapping_add(2 * n + i))?;
            mask[i as usize] |= byte;
        }
        Ok(())
    };
    if animated != 0 {
        or(flags.wrapping_add(i32::from(first) as u32), animated)?;
    }
    if first != 0 && static_len != 0 {
        or(flags, first)?;
    }
    Ok(())
}

/// `0x001c6560` for a channel without flag bit 0: the frame clamped to 0
/// and the clip's frame count less `[0x45dbdc]`.
fn set_frame(
    fp: &mut Fp,
    m: &dyn GuestMemory,
    channel: &mut Channel,
    element: u32,
    frame: u32,
) -> Result<()> {
    debug_assert_eq!(channel.flags & 1, 0, "the overlay's channels never play");
    // `comiss 0, frame`, `ja`.
    channel.frame = if fp.comiss(0, frame) == Some(Ordering::Greater) {
        0
    } else {
        let frames = det::from_int(i32::from(m.u16(at(element, 0x14)?)? as i16));
        let epsilon = m.u32(EPSILON)?;
        let last = fp.sub(frames, epsilon);
        if fp.comiss(frame, last) == Some(Ordering::Greater) {
            last
        } else {
            frame
        }
    };
    Ok(())
}

/// `0x001c6f60(channel, weight, mask 0, cap, records)` into `0x00279d80`.
#[allow(clippy::too_many_arguments)]
fn sample(
    m: &mut Staged<'_>,
    sampler: &mut impl Sampler,
    fp: &mut Fp,
    channel: &Channel,
    element: u32,
    weight: u32,
    cap: u32,
    records: &mut [Record],
) -> Result<()> {
    if channel.preload != 0 && m.u8(at(element, 0x10)?)? != 0 {
        // Only the preload.
        return Ok(());
    }
    let mut interpolate = channel.flags & 0x40 != 0;
    if channel.flags & 1 != 0 {
        let floor = m.u32(FLOOR)?;
        let one = m.u32(ONE)?;
        if fp.ucomiss(channel.rate, floor) != Some(Ordering::Equal)
            && (fp.ucomiss(channel.rate, one) != Some(Ordering::Equal)
                || m.u16(at(ptr(m, 0x0051_0c54)?, 2)?)? != 30)
        {
            interpolate = true;
        }
    }
    let graph = definition(m, channel.graph)?;
    let mask = if channel.flags & 0x800 != 0 {
        at(graph, 0x5c)?
    } else if channel.flags & 0x400 != 0 {
        at(graph, 0x7c)?
    } else {
        0
    };
    let remap = if channel.clip as u16 != u16::MAX {
        remap(m, graph, channel.clip)?
    } else {
        0
    };
    let (element, view) = view(m, graph, channel.clip)?;
    let call = StreamCall {
        mxcsr: MXCSR,
        graph,
        frame: channel.frame,
        weight,
        element,
        cap,
        remap,
        mask,
        interpolate,
        second: None,
        data: view.data,
        sizes: view.sizes,
        nodes: view.nodes,
    };
    sampler.sample(m, call, records)
}

/// `0x001daff0`: an inherited clip's inheritance entry, when it carries a
/// complete remap (`+0x10` and `+8` positive, `+0x14` and `+0xc` set).
fn remap(m: &dyn GuestMemory, graph: u32, clip: u32) -> Result<u32> {
    let inherited = clip as u16 as i16;
    if inherited < 0 || i32::from(inherited) >= m.i32(at(graph, 0x4c)?)? {
        return Ok(0);
    }
    let entry = at(ptr(m, at(graph, 0x50)?)?, (inherited as u32) << 5)?;
    if m.u32(at(entry, 4)?)? == NONE {
        return Ok(0);
    }
    let complete = m.i32(at(entry, 0x10)?)? > 0
        && m.i32(at(entry, 8)?)? > 0
        && m.u32(at(entry, 0x14)?)? != 0
        && m.u32(at(entry, 0xc)?)? != 0;
    Ok(if complete { entry } else { 0 })
}

/// `0x000bd897..0x000bd907`: nodes 1 on whose mask bit is set get their
/// record's pose composed with their parent's matrix, in index order, as
/// the skeleton walk does. The first pose initialises the cutoff.
fn rebuild(
    m: &mut Staged<'_>,
    model: u32,
    records: &[Record],
    mask: &[u8; 32],
    matrices: &mut [NodeMatrix],
) -> Result<()> {
    let nodes = ptr(m, at(model, 0x4c)?)?;
    let parents = (0..matrices.len() as u32)
        .map(|i| -> Result<i16> { Ok(m.u16(at(nodes, i * 0x60 + 4)?)? as i16) })
        .collect::<Result<Vec<_>>>()?;
    let keep: Vec<u32> = mask
        .chunks_exact(4)
        .map(|w| !u32::from_le_bytes(w.try_into().unwrap()))
        .collect();
    let initialised = m.u32(POSE_INIT_FLAGS)? & 1 != 0;
    let threshold = m.u32(if initialised {
        POSE_NORM_THRESHOLD
    } else {
        EPSILON
    })?;
    let mut signs = [0; 4];
    for (i, sign) in signs.iter_mut().enumerate() {
        *sign = m.u32(at(SIGNS, 4 * i as u32)?)?;
    }
    let k = Constants {
        one: m.u32(ONE)?,
        threshold,
        signs,
    };
    let (walk, _) =
        sim_anim::build_matrices_guest(MXCSR, &k, records, &parents, &keep, [[0; 4]; 8], matrices)
            .map_err(|_| Refusal::Palette(PaletteRefusal::OverlayRebuild))?;
    if walk.last.is_some() && !initialised {
        let flags = m.u32(POSE_INIT_FLAGS)?;
        m.set_u32(POSE_INIT_FLAGS, flags | 1)?;
        m.set_u32(POSE_NORM_THRESHOLD, threshold)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const BODY: u32 = 0x0060_0000;
    const STATE: u32 = BODY + 0x600;
    const MANAGER: u32 = BODY + 0x700;
    const POSE: u32 = BODY + 0x200;
    const SOURCE: u32 = BODY + 0x400;
    const MODEL: u32 = 0x0061_0000;
    const MODEL_NODES: u32 = 0x0061_1000;
    const HLMT: u32 = 0x0062_0000;
    const TAG_ENTRIES: u32 = 0x0063_0000;
    const GRAPH: u32 = 0x0064_0000;
    const ELEMENTS: u32 = 0x0064_1000;
    const DATA: u32 = 0x0065_0000;
    const GRAPH_DATUM: u32 = 0xe001_0005;
    /// The start pose (element 0, one frame) and the tracks (element 1,
    /// eight frames).
    const START: u32 = 0xffff;
    const TRACKS_CLIP: u32 = (1 << 16) | 0xffff;

    #[derive(Debug, PartialEq)]
    struct Call {
        element: u32,
        frame: f32,
        weight: f32,
        cap: u32,
        interpolate: bool,
        data: u32,
        nodes: u8,
    }

    #[derive(Default)]
    struct Recorder(Vec<Call>);

    impl Sampler for Recorder {
        fn sample(
            &mut self,
            _: &mut Staged<'_>,
            call: StreamCall,
            records: &mut [Record],
        ) -> Result<()> {
            assert_eq!(records.len(), 3);
            assert_eq!((call.remap, call.mask, call.second), (0, 0, None));
            self.0.push(Call {
                element: call.element,
                frame: f32::from_bits(call.frame),
                weight: f32::from_bits(call.weight),
                cap: call.cap,
                interpolate: call.interpolate,
                data: call.data,
                nodes: call.nodes,
            });
            Ok(())
        }
    }

    fn put_record(m: &mut FakeGuest, at: u32, t: [f32; 3]) {
        m.put_f32(at + 12, 1.0)
            .put_f32(at + 0x10, t[0])
            .put_f32(at + 0x14, t[1])
            .put_f32(at + 0x18, t[2])
            .put_f32(at + 0x1c, 1.0);
    }

    fn put_element(m: &mut FakeGuest, index: u32, frames: u16, data: u32, flags: [u8; 3]) {
        let element = ELEMENTS + index * 0x6c;
        m.put_u8(element + 0x13, 3)
            .put_u16(element + 0x14, frames)
            .put_u32(element + 0x38, data)
            // One byte per flag array, all in the animated stream.
            .put_u8(element + 0x3c + 1, 3);
        for (i, byte) in flags.into_iter().enumerate() {
            m.put_u8(data + i as u32, byte);
        }
    }

    /// Three nodes in a chain. Node 0 is scale 2 at (10, 0, 0); the
    /// records of nodes 1 and 2 are identity rotations at (1, 2, 3) and
    /// (0, 0, 4); their matrices are 7s, so a node the overlay does not
    /// rebuild keeps them.
    fn unit() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_f32(EPSILON, 1e-4)
            .put_f32(ONE, 1.0)
            .put_f32(FLOOR, 0.0)
            .put_f32(STEP, 2.0)
            .put_f32(FACIAL_SCALE, 1.0 / 128.0)
            .put_f32(CHANNEL_SCALE, 0.25)
            .put_u32(SIGNS + 4, 0x8000_0000)
            .put_u32(SIGNS + 8, 0x8000_0000)
            .put_u32(TAGS, TAG_ENTRIES)
            .put_u32(TAG_ENTRIES + 5 * 16 + 8, GRAPH)
            .put_u32(GRAPH + 0x2c, 2)
            .put_u32(GRAPH + 0x30, ELEMENTS)
            .put_u16(BODY + 0x110, 3 * 32)
            .put_u16(BODY + 0x112, 0x400)
            .put_u16(BODY + 0x12a, 0x700)
            .put_u16(BODY + 0x33e, 0x600)
            .put_u32(MANAGER + 0x68, GRAPH_DATUM)
            .put_u32(MODEL + 0x48, 3)
            .put_u32(MODEL + 0x4c, MODEL_NODES)
            .put_u16(MODEL_NODES + 4, u16::MAX)
            .put_u16(MODEL_NODES + 0x60 + 4, 0)
            .put_u16(MODEL_NODES + 0xc0 + 4, 1)
            .put_u32(STATE + 0x30, NONE)
            .put_u32(STATE + 0x34, NONE)
            .put_u16(STATE + 0x36, u16::MAX)
            .put_u32(STATE + 0x5c, NONE)
            .put_f32(POSE, 2.0)
            .put_f32(POSE + 4, 1.0)
            .put_f32(POSE + 0x14, 1.0)
            .put_f32(POSE + 0x24, 1.0)
            .put_f32(POSE + 0x28, 10.0);
        for i in 13..39 {
            m.put_f32(POSE + 4 * i, 7.0);
        }
        m.map(HLMT, 0x100)
            .map(RECORDS, 0x100)
            .map(MATRICES, 0x100)
            .map(POSE_NORM_THRESHOLD, 8);
        put_record(&mut m, SOURCE + 0x20, [1.0, 2.0, 3.0]);
        put_record(&mut m, SOURCE + 0x40, [0.0, 0.0, 4.0]);
        // The start pose touches node 1, the tracks node 2.
        put_element(&mut m, 0, 1, DATA, [0, 0b10, 0]);
        put_element(&mut m, 1, 8, DATA + 0x100, [0, 0, 0b100]);
        m
    }

    fn matrix(m: &Staged<'_>, node: u32) -> [f32; 13] {
        std::array::from_fn(|i| m.f32(MATRICES + node * 0x34 + 4 * i as u32).unwrap())
    }

    const ROOT: [f32; 13] = [2., 1., 0., 0., 0., 1., 0., 0., 0., 1., 10., 0., 0.];
    const NODE_1: [f32; 13] = [2., 1., 0., 0., 0., 1., 0., 0., 0., 1., 12., 4., 6.];
    const NODE_2: [f32; 13] = [2., 1., 0., 0., 0., 1., 0., 0., 0., 1., 12., 4., 14.];

    #[test]
    fn a_speaking_unit_samples_its_start_pose_and_tracks_and_rebuilds_the_nodes_they_touch() {
        let mut m = unit();
        m.put_u16(STATE + 0x36, 3)
            .put_f32(STATE + 0x40, 0.5)
            .put_u32(STATE + 0x30, START)
            .put_u32(STATE + 0x34, TRACKS_CLIP);
        // Track 0: frame 2, value 64: 64 / 128 * 0.5. Track 1: frame 9 is
        // past the clip's 8. Track 2: value 0 weighs under the floor.
        // Track 3: frame -1 clamps to 0, value -128: -1 * 0.5.
        for (t, frame, value) in [(0, 2i8, 64i8), (1, 9, 100), (2, 5, 0), (3, -1, -128)] {
            m.put_u8(STATE + 0x44 + t, frame as u8)
                .put_u8(STATE + 0x50 + t, value as u8);
        }
        let mut staged = Staged::new(&m);
        let mut calls = Recorder::default();
        let pose = apply(&mut staged, &mut calls, BODY, MODEL, HLMT, POSE).unwrap();
        assert_eq!(pose, MATRICES);
        let call = |element: u32, frame, weight| Call {
            element: ELEMENTS + element * 0x6c,
            frame,
            weight,
            cap: 3,
            interpolate: false,
            data: DATA + element * 0x100,
            nodes: 3,
        };
        assert_eq!(
            calls.0,
            [call(0, 0.0, 0.5), call(1, 2.0, 0.25), call(1, 0.0, -0.5)]
        );
        assert_eq!(matrix(&staged, 0), ROOT);
        assert_eq!(matrix(&staged, 1), NODE_1);
        assert_eq!(matrix(&staged, 2), NODE_2);
        // The records are copied as the sampler left them; the sim's pose
        // is not written.
        assert_eq!(
            staged.bytes(RECORDS, 96).unwrap(),
            m.bytes(SOURCE, 96).unwrap()
        );
        assert_eq!(staged.f32(POSE + 0x34 + 0x28).unwrap(), 7.0);
        // The first pose initialises the cutoff.
        assert_eq!(staged.u32(POSE_INIT_FLAGS).unwrap() & 1, 1);
        assert_eq!(staged.f32(POSE_NORM_THRESHOLD).unwrap(), 1e-4);
    }

    #[test]
    fn live_channels_sample_their_clip_two_frames_apart_and_hlmt_nodes_are_rebuilt_too() {
        let mut m = unit();
        // Fade 0 with no sequence: the facial step does nothing. Channel 2
        // at frame 4 with level 51, channel 3 at frame 6 with level 4,
        // channel 4 at frame 8, which the clip's 8 frames do not pass.
        m.put_u32(STATE + 0x5c, TRACKS_CLIP)
            .put_u8(STATE + 0x6e + 2, 51)
            .put_u8(STATE + 0x6e + 3, 4)
            .put_u8(STATE + 0x6e + 4, 255)
            // The model's own mask names node 1.
            .put_u8(HLMT + 0xa4, 0b10);
        let mut staged = Staged::new(&m);
        let mut calls = Recorder::default();
        apply(&mut staged, &mut calls, BODY, MODEL, HLMT, POSE).unwrap();
        let call = |frame, weight| Call {
            element: ELEMENTS + 0x6c,
            frame,
            weight,
            cap: 3,
            interpolate: true,
            data: DATA + 0x100,
            nodes: 3,
        };
        assert_eq!(calls.0, [call(4.0, 12.75), call(6.0, 1.0)]);
        assert_eq!(matrix(&staged, 1), NODE_1);
        assert_eq!(matrix(&staged, 2), NODE_2);
    }

    #[test]
    fn untouched_nodes_keep_the_copied_matrices() {
        let mut m = unit();
        m.put_u16(STATE + 0x36, 3).put_u8(STATE + 2, 2);
        // Phase 2 at fade 0 wants the transition clip, which has too few
        // frames: nothing samples and no node is rebuilt.
        m.put_u32(STATE + 0x34, TRACKS_CLIP);
        let mut staged = Staged::new(&m);
        let mut calls = Recorder::default();
        apply(&mut staged, &mut calls, BODY, MODEL, HLMT, POSE).unwrap();
        assert!(calls.0.is_empty());
        assert_eq!(matrix(&staged, 1), [7.0; 13]);
        assert_eq!(staged.u32(POSE_INIT_FLAGS).unwrap(), 0);
    }

    #[test]
    fn the_transition_pose_samples_frame_17_weighted_by_phase() {
        let mut m = unit();
        m.put_u16(STATE + 0x36, 3)
            .put_u8(STATE + 2, 5)
            .put_f32(RAMP_DOWN, 0.25)
            .put_u32(STATE + 0x34, TRACKS_CLIP)
            .put_u16(ELEMENTS + 0x6c + 0x14, 30)
            .put_u8(HLMT + 0xa4, 0b10);
        let mut staged = Staged::new(&m);
        let mut calls = Recorder::default();
        apply(&mut staged, &mut calls, BODY, MODEL, HLMT, POSE).unwrap();
        // (7 - 5) * 0.25.
        assert_eq!(
            calls.0,
            [Call {
                element: ELEMENTS + 0x6c,
                frame: 17.0,
                weight: 0.5,
                cap: 3,
                interpolate: false,
                data: DATA + 0x100,
                nodes: 3,
            }]
        );
        assert_eq!(matrix(&staged, 2), NODE_2);
    }

    #[test]
    fn an_unresident_clip_is_left_out_and_a_short_record_block_is_named() {
        let mut m = unit();
        m.put_u16(STATE + 0x36, 3)
            .put_f32(STATE + 0x40, 0.5)
            .put_u32(STATE + 0x30, START)
            .put_u8(ELEMENTS + 0x16, 0x10)
            .put_u32(GRAPH + 0xb0, 0x0066_0000)
            .put_u32(0x0066_0000 + 0xc, NONE);
        let refusal = |m: &FakeGuest| {
            let mut staged = Staged::new(m);
            apply(
                &mut staged,
                &mut Recorder::default(),
                BODY,
                MODEL,
                HLMT,
                POSE,
            )
            .err()
        };
        // Not resident: the clip is left out and the unit draws without it
        // (retail's get would load it and wait).
        assert_eq!(refusal(&m), None);
        m.put_u16(BODY + 0x110, 2 * 32);
        assert_eq!(
            refusal(&m),
            Some(Refusal::Palette(PaletteRefusal::OverlayRecords {
                size: 64,
                nodes: 3
            }))
        );
    }
}
