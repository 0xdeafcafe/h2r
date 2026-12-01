//! The texture camera `0x00025820` (docs/rewrites/native-render/world/texture-camera.md):
//! before each game record, retail draws a second game view under the
//! camera a cinematic script placed on an object's marker
//! (`texture_camera_set_object_marker`, `0x00025600`) and copies the view's
//! colour into render target `0x12` (`0x000352e0(0x12, 1)`, `0x00025923`),
//! which a cinematic screen's layer 3 samples as engine texture 18
//! (`0x000198bf`: `0x00025960`'s target).
//!
//! Here the extra view is the same view code as a game record's
//! ([`super::super::game_view`]) over the record copy at `0x0055eed8`, with
//! its own [`ViewKey`](frame_scene::ViewKey) ([`VIEW_BIT`] set in the view
//! index, the player -1), and the copy is a `FrameOp::Copy` of the scene
//! colour into `Game(0x12)` ([`copy_to_target`]).
//!
//! The record at `+0x0c` is the camera: position at `+0`, forward at
//! `+0xc`, up at `+0x18`, the field of view at `+0x28`; `+0x80` keeps a
//! copy of the camera (the display one). Retail copies the game record in
//! whole only the first time (bit 0 of `[0x0055eff0]`); later frames change
//! only the player, camera and field of view, as [`build_record`] does.

use std::sync::atomic::{AtomicBool, Ordering};

use engine::view_records::record;
use frame_scene::NodeMatrix;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// The block `0x00025600` fills (`0x30` bytes): the object (none -1, or 0
/// before the first set), then the marker's name (`+4`, 32 bytes), its id
/// (`+0x24`, `[0x004b9994]`), the field of view in degrees (`+0x28`) and
/// the two warning flags (`+0x2c`, `+0x2d`).
pub(in crate::one_frame) const BLOCK: u32 = 0x004b_9970;
pub(in crate::one_frame) const BLOCK_SIZE: usize = 0x30;
const MARKER: u32 = 0x004b_9994;
const FIELD_OF_VIEW: u32 = 0x004b_9998;
const MARKER_MISSED: u32 = 0x004b_999c;
const MARKER_MANY: u32 = 0x004b_999d;
const SCENARIO: u32 = 0x004e_0350;
const CINEMATIC: u32 = 0x0051_0c50;
/// The byte that, set, keeps the picture from being copied into the target
/// (`0x0002590e`); the sim's `0x00025600` and `texture_camera_off` clear it.
pub(in crate::one_frame) const NO_COPY: u32 = 0x0050_93fc;
/// The record copy retail draws the view from, its copied flags and its
/// size in words.
const RECORD: u32 = 0x0055_eed8;
const RECORD_COPIED: u32 = 0x0055_eff0;
const RECORD_WORDS: usize = 0x46;
/// `[0x0045dbd8]` (zero) and `[0x0045dc54]` (degrees to radians).
const ZERO: u32 = 0x0045_dbd8;
const DEGREES: u32 = 0x0045_dc54;
/// An object body's model word (`0x00025743`): -1 draws no view.
const BODY_MODEL: u32 = 0xac;
/// `0x000b8d30`, the marker transforms (`ebx` the out block, `cl` 0, the
/// stack the object, the marker and the capacity); the first frame is at
/// `+0x38` of the block.
const MARKER_TRANSFORMS: u32 = guest_layout::points::SIM_MARKER_TRANSFORMS.base;
const MARKER_FRAME: u32 = 0x38;
const MARKER_CAPACITY: u32 = 2;
/// The stack the marker call reserves, and where its out block sits in it
/// (two blocks of `0x6c` bytes fit).
const RESERVE: u32 = 0x200;
const OUT_BELOW: u32 = 0x1f0;
/// The render target the view's colour is copied into.
pub(in crate::one_frame) const TARGET: u32 = 0x12;
/// Set in the view index of the texture camera's view, which its record
/// copy shares with the game record: [`frame_scene::ViewKey`] names the
/// view by index and the frame graph's cameras by it alone.
pub(in crate::one_frame) const VIEW_BIT: u8 = 0x80;

/// Whether the frame's texture camera view was copied into its target: what
/// a screen's layer 3 samples (engine texture 18) instead of the rasterizer
/// default.
static LIVE: AtomicBool = AtomicBool::new(false);

/// Whether the texture camera's view is being drawn (`one_frame::texture_camera`).
static DRAWING: AtomicBool = AtomicBool::new(false);

/// Marks the texture camera's view as being drawn, or done.
pub(in crate::one_frame) fn set_drawing(drawing: bool) {
    DRAWING.store(drawing, Ordering::Relaxed);
}

/// The scene's view index for the guest's view index `index`
/// (`VIEW_INDEX`, `0x004ba050`): the texture camera's view runs under its
/// record copy's index, which is the game record's, so the guest's own
/// tables stay those of the record; the scene names it [`VIEW_BIT`] apart
/// ([`frame_scene::ViewKey`]). Everything that files into the open view
/// by the guest's index (late layers, post, stages in a slot) goes
/// through here, or it files into the game record's view instead of the
/// open one.
pub fn scene_view(index: u32) -> u32 {
    scene_view_when(DRAWING.load(Ordering::Relaxed), index)
}

fn scene_view_when(drawing: bool, index: u32) -> u32 {
    if drawing && index < u32::from(VIEW_BIT) {
        index | u32::from(VIEW_BIT)
    } else {
        index
    }
}

/// Whether this frame's texture camera picture is in target `0x12`.
pub fn live() -> bool {
    LIVE.load(Ordering::Relaxed)
}

/// Records that this frame has (or has not) a texture camera picture.
pub(in crate::one_frame) fn set_live(live: bool) {
    LIVE.store(live, Ordering::Relaxed);
}

/// What `0x000256f0` finds the script asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::one_frame) struct Wanted {
    pub object: u32,
    /// The marker's id; 0 asks for the object's first node.
    pub marker: u32,
}

/// `0x000256f0`'s gate (`0x000256f6..0x00025751`): a scenario, an object
/// set, alive, and with a model.
pub(in crate::one_frame) fn wanted(m: &mut dyn GuestMemory) -> Result<Option<Wanted>, MemFault> {
    let object = m.u32(BLOCK)?;
    if m.u32(SCENARIO)? == 0 || object == u32::MAX {
        return Ok(None);
    }
    let Some(body) = scene_extract::layout::objects::body(&crate::native_world::Mem(&mut *m), object) else {
        return Ok(None);
    };
    if m.u16(body + BODY_MODEL)? == 0xffff {
        return Ok(None);
    }
    Ok(Some(Wanted { object, marker: m.u32(MARKER)? }))
}

/// The frame the camera sits at (`0x000256f0`'s result): the marker's
/// first frame, else the object's first node. `None` draws no view; when
/// the object has no node either, the camera is switched off
/// (`0x000255e0`, [`reset_block`]).
pub(in crate::one_frame) async fn frame(cx: &Cx, w: Wanted) -> Result<Option<NodeMatrix>, EntryError> {
    if w.marker != 0 {
        let out = cx.entry().esp.wrapping_sub(OUT_BELOW);
        let call = GuestCall::new(MARKER_TRANSFORMS)
            .ebx(out)
            .ecx(0)
            .args([w.object, w.marker, MARKER_CAPACITY])
            .reserve(RESERVE);
        let found = cx.call(call).await?.eax as u16 as i16;
        if found > 0 {
            return cx.write(|m| {
                if found > 1 && m.u8(MARKER_MANY)? == 0 {
                    m.set_u8(MARKER_MANY, 1)?;
                }
                read_frame(m, out + MARKER_FRAME).map(Some)
            }).map_err(Into::into);
        }
    }
    cx.write(|m| {
        if w.marker != 0 && m.u8(MARKER_MISSED)? == 0 {
            m.set_u8(MARKER_MISSED, 1)?;
        }
        let read = crate::native_world::Mem(&mut *m);
        let node = scene_extract::layout::objects::read_object(&read, w.object)
            .and_then(|o| o.nodes.first().copied());
        if node.is_none() {
            reset_block(m)?;
        }
        Ok::<_, MemFault>(node)
    })
    .map_err(Into::into)
}

fn read_frame(m: &dyn GuestMemory, at: u32) -> Result<NodeMatrix, MemFault> {
    let mut w = [0.0f32; 13];
    for (i, w) in w.iter_mut().enumerate() {
        *w = m.f32(at + 4 * i as u32)?;
    }
    Ok(NodeMatrix::from_words(&w))
}

/// `0x00025820`'s record (`0x0002586c..0x00025909`): the game record
/// `source` copied once, then its player -1, its camera at `frame` and the
/// script's field of view (kept as the record's when the script gave 0),
/// the camera copied to the display one (`+0x80`). The record to draw.
pub(in crate::one_frame) fn build_record(m: &mut dyn GuestMemory, source: u32, frame: &NodeMatrix) -> Result<u32, MemFault> {
    let copied = m.u32(RECORD_COPIED)?;
    if copied & 1 == 0 {
        let mut bytes = [0u8; RECORD_WORDS * 4];
        m.read(source, &mut bytes)?;
        m.write(RECORD, &bytes)?;
        m.set_u32(RECORD_COPIED, copied | 1)?;
    }
    let camera = RECORD + record::CAMERA;
    let words = frame.position.iter().chain(&frame.forward).chain(&frame.up);
    for (i, w) in words.enumerate() {
        m.set_f32(camera + 4 * i as u32, *w)?;
    }
    m.set_u32(RECORD + 8, u32::MAX)?;
    let fov = m.f32(FIELD_OF_VIEW)?;
    if fov != m.f32(ZERO)? {
        m.set_f32(camera + 0x28, fov * m.f32(DEGREES)?)?;
    }
    let mut bytes = [0u8; record::CAMERA_SIZE as usize];
    m.read(camera, &mut bytes)?;
    m.write(RECORD + record::SCRATCH, &bytes)?;
    Ok(RECORD)
}

/// The block cleared, as `0x000255e0` does: zeroed, the object -1, the
/// copy byte clear.
pub(in crate::one_frame) fn reset_block(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    m.write(BLOCK, &[0; BLOCK_SIZE])?;
    m.set_u32(BLOCK, u32::MAX)?;
    m.set_u8(NO_COPY, 0)
}

/// The end of `0x00025820` (`0x00025928..0x00025955`): unless the cinematic
/// holds it (`[[0x00510c50] + 5]`), the camera is cleared for the next
/// frame.
pub(in crate::one_frame) fn end(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let cinematic = m.u32(CINEMATIC)?;
    if cinematic == 0 || m.u8(cinematic + 5)? == 0 {
        reset_block(m)?;
    }
    Ok(())
}

/// The view's colour into target `0x12` (`0x00025909..0x00025923`), unless
/// the copy byte holds it. Marks the picture live for the frame's screens.
/// `false` when the device keeps no such copy (no host).
pub(in crate::one_frame) fn copy_to_target(m: &mut dyn GuestMemory) -> Result<bool, MemFault> {
    let copied = m.u8(NO_COPY)? == 0
        && crate::native_targets::host().is_some_and(|host| host.take_scene(m, TARGET));
    set_live(copied);
    Ok(copied)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> guest_layout::FlatMemory {
        guest_layout::FlatMemory::new(0x0040_0000, 0x0018_0000)
    }

    fn frame() -> NodeMatrix {
        NodeMatrix {
            scale: 1.0,
            forward: [0.0, 1.0, 0.0],
            left: [-1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            position: [10.0, 20.0, 30.0],
        }
    }

    /// The guest's view index in the texture camera's view is its record
    /// copy's (0); the scene's is that with [`VIEW_BIT`], which is the open
    /// view's key.
    #[test]
    fn the_scene_names_the_texture_view_by_the_view_bit() {
        assert_eq!(scene_view_when(false, 0), 0, "the game record's own view");
        assert_eq!((scene_view_when(true, 0), scene_view_when(true, 2)), (0x80, 0x82));
        assert_eq!(scene_view_when(true, u32::MAX), u32::MAX, "no view stays none");
    }

    #[test]
    fn nothing_is_wanted_without_a_scenario_or_an_object() {
        let mut m = memory();
        m.set_u32(BLOCK, 0xe123_0004).unwrap();
        assert_eq!(wanted(&mut m).unwrap(), None, "no scenario");
        m.set_u32(SCENARIO, 0x1000).unwrap();
        m.set_u32(BLOCK, u32::MAX).unwrap();
        assert_eq!(wanted(&mut m).unwrap(), None, "no object");
    }

    #[test]
    fn the_record_is_the_game_record_under_the_marker_frame() {
        let mut m = memory();
        let source = 0x0047_f0f8;
        m.set_u32(source + 4, 3).unwrap();
        m.set_u32(source + 8, 1).unwrap();
        m.set_f32(source + record::CAMERA + 0x28, 1.0).unwrap();
        m.set_f32(ZERO, 0.0).unwrap();
        m.set_f32(DEGREES, 0.017453292).unwrap();
        m.set_f32(FIELD_OF_VIEW, 90.0).unwrap();
        let at = build_record(&mut m, source, &frame()).unwrap();
        assert_eq!(at, RECORD);
        assert_eq!((m.u32(RECORD + 4).unwrap(), m.u32(RECORD + 8).unwrap()), (3, u32::MAX), "index kept, player -1");
        let camera = RECORD + record::CAMERA;
        let read = |o: u32| m.f32(camera + o).unwrap();
        assert_eq!([read(0), read(4), read(8)], [10.0, 20.0, 30.0], "position");
        assert_eq!([read(0xc), read(0x10), read(0x14)], [0.0, 1.0, 0.0], "forward");
        assert_eq!([read(0x18), read(0x1c), read(0x20)], [0.0, 0.0, 1.0], "up");
        assert!((read(0x28) - 90.0 * 0.017453292).abs() < 1e-6, "degrees to radians");
        assert_eq!(m.f32(RECORD + record::SCRATCH + 0x28).unwrap(), read(0x28), "the display camera copy");
        assert_eq!(m.u32(RECORD_COPIED).unwrap(), 1);
    }

    #[test]
    fn the_record_is_copied_whole_once_and_a_zero_field_of_view_keeps_the_records() {
        let mut m = memory();
        let source = 0x0047_f0f8;
        m.set_u32(source + 4, 1).unwrap();
        m.set_f32(source + record::CAMERA + 0x28, 1.25).unwrap();
        build_record(&mut m, source, &frame()).unwrap();
        assert_eq!(m.f32(RECORD + record::CAMERA + 0x28).unwrap(), 1.25, "no field of view of its own");
        m.set_u32(source + 4, 2).unwrap();
        build_record(&mut m, source, &frame()).unwrap();
        assert_eq!(m.u32(RECORD + 4).unwrap(), 1, "the later frames keep the first copy's index");
    }

    #[test]
    fn the_camera_clears_unless_the_cinematic_holds_it() {
        let mut m = memory();
        m.write(BLOCK, &[7; BLOCK_SIZE]).unwrap();
        m.set_u32(BLOCK, 0).unwrap();
        m.set_u8(NO_COPY, 1).unwrap();
        end(&mut m).unwrap();
        assert_eq!(m.u32(BLOCK).unwrap(), u32::MAX);
        assert_eq!(m.u32(BLOCK + 0x2c).unwrap(), 0);
        assert_eq!(m.u8(NO_COPY).unwrap(), 0);

        let cinematic = 0x0050_0000;
        m.set_u32(CINEMATIC, cinematic).unwrap();
        m.set_u8(cinematic + 5, 1).unwrap();
        m.set_u8(NO_COPY, 1).unwrap();
        m.set_u32(BLOCK + 0x2c, 9).unwrap();
        end(&mut m).unwrap();
        assert_eq!((m.u32(BLOCK + 0x2c).unwrap(), m.u8(NO_COPY).unwrap()), (9, 1));
    }

    #[test]
    fn the_copy_byte_keeps_the_picture_out_of_the_target() {
        let mut m = memory();
        m.set_u8(NO_COPY, 1).unwrap();
        assert!(!copy_to_target(&mut m).unwrap());
        assert!(!live());
    }
}
