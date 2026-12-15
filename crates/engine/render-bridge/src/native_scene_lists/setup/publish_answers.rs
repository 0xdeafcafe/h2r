//! What the sim answers at publish, on the game thread, for the frame
//! path's walk in place of the game state it would read
//! (docs/engine/frame-scene/frame-scene.md, "6.1 Object planning on the
//! render thread"): each published object's function values
//! ([`functions`]) and each unit's drawn pose ([`pose`]). The walk takes
//! these from `frame_scene::ObjectRecords` and never runs the function
//! evaluator or reads the arena's animation state.

use engine::sim_objects::functions::library::function_answer;
use frame_scene::{DrawnPose, FunctionAnswer, ObjectFunctions};

use super::functions::{ENV, Read, names};
use super::staged::Staged;
use super::*;

/// A tag entry's group (`+0`): the names are read from a `shad` only.
const SHADER_GROUP: u32 = u32::from_be_bytes(*b"shad");
/// The render model's materials block (`mode +0x60`, 32 bytes a material,
/// its shader at `+0xc`).
const MATERIALS: u32 = 0x60;
const MATERIAL_STRIDE: u32 = 0x20;
const MATERIAL_SHADER: u32 = 0xc;
/// The camouflage shader `sections::effects` takes: `[0x00485a80] + 0xd0`.
const CAMO_GLOBALS: u32 = 0x0048_5a80;
const CAMO_SHADER: u32 = 0xd0;
/// The hlmt's variant overlay row (`+0x60` count, `+0x64` the row) and the
/// shaders `sections::effects` takes from it, first person's and not; the
/// function overlay's shader (`+0xf4`) and its name (`+0xf8`).
const VARIANT_ROWS: u32 = 0x60;
const VARIANT_SHADERS: [u32; 4] = [0x80, 0x88, 0xec, 0xf4];
const FUNCTION_OVERLAY: u32 = 0xf4;
const FUNCTION_OVERLAY_NAME: u32 = 0xf8;

/// Every shader the records of the object at `body` can draw with: its
/// render model's materials (hlmt `+4`, `mode +0x64`), the camouflage
/// shader, the hlmt's variant overlay shaders and its function overlay's
/// (`sections::effects`), each once, none skipped. A part's shader is a
/// material's or the record's override, which is one of the overlays'
/// (`first_person_items`: the record's attachment). Blocks that do not
/// read give none.
pub(super) fn object_shaders(m: &dyn GuestMemory, tags: u32, body: u32) -> Vec<u32> {
    let mut out = Vec::new();
    let mut push = |shader: u32| {
        if shader != NONE && !out.contains(&shader) {
            out.push(shader);
        }
    };
    let _ = (|| -> Result<()> {
        push(m.u32(at(ptr(m, CAMO_GLOBALS)?, CAMO_SHADER)?)?);
        Ok(())
    })();
    let _ = (|| -> Result<()> {
        let hlmt = m.u32(at(tag(m, tags, m.u32(body)?)?, 0x38)?)?;
        if hlmt == NONE {
            return Ok(());
        }
        let hlmt = tag(m, tags, hlmt)?;
        if m.i32(at(hlmt, VARIANT_ROWS)?)? > 0 {
            let row = ptr(m, at(hlmt, VARIANT_ROWS + 4)?)?;
            for field in VARIANT_SHADERS {
                push(m.u32(at(row, field)?)?);
            }
        }
        push(m.u32(at(hlmt, FUNCTION_OVERLAY)?)?);
        let model = m.u32(at(hlmt, 4)?)?;
        if model == NONE {
            return Ok(());
        }
        let model = tag(m, tags, model)?;
        let count = m.i32(at(model, MATERIALS)?)?.clamp(0, 0x1000) as u32;
        if count == 0 {
            return Ok(());
        }
        let block = ptr(m, at(model, MATERIALS + 4)?)?;
        for i in 0..count {
            push(m.u32(at(block, i * MATERIAL_STRIDE + MATERIAL_SHADER)?)?);
        }
        Ok(())
    })();
    out
}

/// The function values the sim publishes for the object `handle` (body
/// `body`): the evaluator's answer for name 0, for each function input of each `shad`
/// among [`object_shaders`], and for the function overlay's name (hlmt
/// `+0xf8`, when it has an overlay shader). Evaluated on the game thread
/// with the arena as the walk's evaluator would read it.
pub(super) fn functions(m: &dyn GuestMemory, tags: u32, handle: u32, body: u32) -> ObjectFunctions {
    let mut wanted = Vec::new();
    for shader in object_shaders(m, tags, body) {
        let group = tag_group(m, tags, shader);
        if group == Some(SHADER_GROUP) {
            names(m, tags, shader, &mut wanted);
        }
    }
    let overlay = || -> Result<Option<u32>> {
        let hlmt = m.u32(at(tag(m, tags, m.u32(body)?)?, 0x38)?)?;
        if hlmt == NONE {
            return Ok(None);
        }
        let hlmt = tag(m, tags, hlmt)?;
        if m.u32(at(hlmt, FUNCTION_OVERLAY)?)? == NONE {
            return Ok(None);
        }
        Ok(Some(m.u32(at(hlmt, FUNCTION_OVERLAY_NAME)?)?))
    };
    if let Ok(Some(name)) = overlay()
        && !wanted.contains(&name)
    {
        wanted.push(name);
    }
    let mem = Read(m);
    let answers = std::iter::once(0)
        .chain(wanted)
        .map(|name| {
            let answer = match function_answer(&mem, ENV, handle, name) {
                Ok(value) => FunctionAnswer::Value(value),
                Err(why) => FunctionAnswer::Declined(why),
            };
            (name, answer)
        })
        .collect();
    ObjectFunctions::new(answers)
}

/// A tag's group (`+0` of its entry), when its entry names it.
pub(super) fn tag_group(m: &dyn GuestMemory, tags: u32, datum: u32) -> Option<u32> {
    tag(m, tags, datum).ok()?;
    m.u32(at(tags, (datum & 0xffff) * 16).ok()?).ok()
}

/// The drawn pose the sim publishes for `handle` (`palette::object_pose`
/// over a dropped overlay): `None` when the walk draws the sim's pose,
/// else the drawn copy's matrices, the model's `nodes` of them
/// (`palette::fill` reads no more), or why it did not build. Run after
/// the lighting step, from the arena's animation cache and the look
/// adjust's observers.
pub(super) fn pose(m: &dyn GuestMemory, tags: u32, objects: Pool, handle: u32) -> Option<DrawnPose> {
    let mut staged = Staged::new(m);
    match super::palette::drawn_pose(&mut staged, tags, objects, handle) {
        Ok(None) => None,
        Ok(Some(bytes)) => Some(DrawnPose::Matrices(bytes)),
        Err(why) => Some(DrawnPose::Refused(format!("{why:?}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const TABLE: u32 = 0x0001_0000;
    const BODY: u32 = 0x0002_0000;
    const HANDLE: u32 = 0x7100_0000;

    /// Tag `i`'s datum.
    const fn datum(i: u32) -> u32 {
        0xe000_0000 | i
    }

    /// Tag `i` of `group` with its data at `data`.
    fn put_tag(m: &mut FakeGuest, i: u32, group: &[u8; 4], data: u32) {
        let entry = TABLE + i * 16;
        m.put_u32(entry, u32::from_be_bytes(*group)).put_u32(entry + 4, datum(i)).put_u32(entry + 8, data);
    }

    /// A shader at `data` whose one property reads `input` and `range`.
    fn put_shader(m: &mut FakeGuest, i: u32, group: &[u8; 4], data: u32, input: u32, range: u32) {
        put_tag(m, i, group, data);
        m.put_u32(data + 0x20, 1).put_u32(data + 0x24, data + 0x100);
        m.put_u32(data + 0x100 + 0x3c, 1).put_u32(data + 0x100 + 0x40, data + 0x200);
        m.put_u32(data + 0x200, input).put_u32(data + 0x204, range);
    }

    /// An object (tag 1) whose hlmt (2) has a variant row naming shader
    /// 5, a function overlay of shader 6 and name `0x55`, and a render
    /// model (3) of two materials: shader 4 and tag 7, a Halo 1 shader.
    /// The camouflage shader is 4 again.
    fn object() -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(BODY, datum(1));
        put_tag(&mut m, 1, b"bipd", 0x11000);
        m.put_u32(0x11000 + 0x38, datum(2));
        put_tag(&mut m, 2, b"hlmt", 0x12000);
        m.put_u32(0x12000 + 4, datum(3))
            .put_u32(0x12000 + VARIANT_ROWS, 1)
            .put_u32(0x12000 + VARIANT_ROWS + 4, 0x12800);
        m.put_u32(0x12800 + 0x80, datum(5));
        for field in [0x88, 0xec, 0xf4] {
            m.put_u32(0x12800 + field, NONE);
        }
        m.put_u32(0x12000 + FUNCTION_OVERLAY, datum(6)).put_u32(0x12000 + FUNCTION_OVERLAY_NAME, 0x55);
        put_tag(&mut m, 3, b"mode", 0x13000);
        m.put_u32(0x13000 + MATERIALS, 2).put_u32(0x13000 + MATERIALS + 4, 0x13800);
        m.put_u32(0x13800 + MATERIAL_SHADER, datum(4))
            .put_u32(0x13800 + MATERIAL_STRIDE + MATERIAL_SHADER, datum(7));
        m.put_u32(CAMO_GLOBALS, 0x14000).put_u32(0x14000 + CAMO_SHADER, datum(4));
        put_shader(&mut m, 4, b"shad", 0x15000, 7, 9);
        put_shader(&mut m, 5, b"shad", 0x16000, 21, 0);
        put_tag(&mut m, 6, b"shad", 0x17000);
        m.put_u32(0x17000 + 0x20, 0);
        // A Halo 1 shader: its bytes are not a `shad`'s and name nothing.
        put_shader(&mut m, 7, b"soso", 0x18000, 99, 98);
        m
    }

    #[test]
    fn an_objects_shaders_are_its_materials_and_overlays_each_once() {
        let shaders = object_shaders(&object(), TABLE, BODY);
        assert_eq!(shaders, [datum(4), datum(5), datum(6), datum(7)]);
        // No hlmt: the camouflage shader only.
        let mut bare = object();
        bare.put_u32(0x11000 + 0x38, NONE);
        assert_eq!(object_shaders(&bare, TABLE, BODY), [datum(4)]);
    }

    /// The sim publishes an answer for name 0, each function input of each
    /// `shad` the object can draw with and the function overlay's name; a
    /// Halo 1 shader's bytes name none. A name the evaluator declines is
    /// published as declined.
    #[test]
    fn publish_answers_each_name_the_objects_shaders_read() {
        let published = functions(&object(), TABLE, HANDLE, BODY);
        for name in [0, 7, 9, 21, 0x55] {
            assert!(published.get(name).is_some(), "name {name:#x}");
        }
        assert_eq!(published.len(), 5);
        assert!(published.get(99).is_none() && published.get(98).is_none());
    }

    #[test]
    fn a_unit_that_draws_the_sims_pose_publishes_none() {
        const POOL: u32 = 0x0003_0000;
        const SLOTS: u32 = 0x0003_0100;
        let mut m = object();
        m.put_u32(POOL + 0x24, 12).put_u32(POOL + 0x38, 1).put_u32(POOL + 0x44, SLOTS);
        m.put_u16(SLOTS, 0x7100).put_u32(SLOTS + 8, BODY);
        m.put_u16(BODY + 0x112, u16::MAX);
        let objects = Pool::read(&m, POOL, 12).unwrap();
        assert_eq!(pose(&m, TABLE, objects, HANDLE), None);
    }
}
