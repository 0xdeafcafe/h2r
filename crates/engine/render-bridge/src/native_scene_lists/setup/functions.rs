//! The object function values a model's shaders animate their constants
//! by (docs/engine/native-render/objects/native-objects.md, "Object function inputs").
//!
//! A shader property with a non-zero input reads the object's function
//! value: `0x0001b230` calls the current lighting's callback (`+4`, with
//! its context `+0`, the object) with the property's input and its range
//! input. The object lighting's callback is `0x000be8b0`, which gives
//! `0x000bab40`'s value of the name for the object, or 0 when `bab40`
//! answers false. The draw has no guest memory, so the setup evaluates
//! the names the object's parts' shaders carry and the lighting copy
//! holds the values ([`frame_scene::Lighting::functions`]).

use ::sim_objects::functions::evaluator::{Env, Memory};
use engine::sim_objects::functions::arm::function_answer;
use frame_scene::FunctionValues;

use super::*;

/// What `0x0003ddd0` stores at the lighting record's `+0x48`: the
/// callback the values are those of.
const CALLBACK: u32 = 0x000b_e8b0;
/// A shader's compiled postprocess block (`shad +0x20`) and, in its
/// first element, the animated properties block (`+0x3c`, stride 0x14:
/// the input, then the range input).
const POSTPROCESS: u32 = 0x20;
const PROPERTIES: u32 = 0x3c;
const PROPERTY_STRIDE: u32 = 0x14;
/// The float state the setup runs under (`lighting::SETUP_FPU`, MXCSR
/// `0x1f80`) with the precision flag sticky (`0x20`), the state the
/// evaluator's exact path takes (`sim_core::det::fast_env`). The setup
/// keeps no MXCSR, so a precision flag the guest's arithmetic would raise
/// has no reader, and every value is the one it computes at `0x1f80`.
/// At `0x1f80` itself the evaluator declines every call as a float
/// state, and no object's function values were given.
const ENV: Env = Env { mxcsr: 0x1fa0, x87_control: 0x027f, x87_ready: true };

/// Guest memory as the evaluator reads it.
struct Read<'a>(&'a dyn GuestMemory);

impl Memory for Read<'_> {
    fn u32(&self, at: u32) -> Option<u32> {
        self.0.u32(at).ok()
    }
    fn u16(&self, at: u32) -> Option<u16> {
        self.0.u16(at).ok()
    }
    fn u8(&self, at: u32) -> Option<u8> {
        self.0.u8(at).ok()
    }
}

/// The non-zero function inputs of the properties of `shader` (a tag
/// datum): the names `0x0001b230` asks the callback. A shader whose
/// blocks do not read names none.
fn names(m: &dyn GuestMemory, tags: u32, shader: u32, out: &mut Vec<u32>) {
    let mut walk = || -> Result<()> {
        let root = tag(m, tags, shader)?;
        let (count, block) = (m.u32(at(root, POSTPROCESS)?)?, m.u32(at(root, POSTPROCESS + 4)?)?);
        if count == 0 || block == 0 {
            return Ok(());
        }
        let (count, block) = (m.u32(at(block, PROPERTIES)?)?, m.u32(at(block, PROPERTIES + 4)?)?);
        if count == 0 || block == 0 {
            return Ok(());
        }
        for i in 0..count.min(0x1000) {
            let property = at(block, i * PROPERTY_STRIDE)?;
            for name in [m.u32(property)?, m.u32(at(property, 4)?)?] {
                if name != 0 && !out.contains(&name) {
                    out.push(name);
                }
            }
        }
        Ok(())
    };
    let _ = walk();
}

/// Gives each model's lighting the function values of the names its
/// parts' shaders read. Without a part (the display views) or with a
/// lighting whose callback is not `0x000be8b0`, the table stays empty and
/// the draws read game-time properties only. A name the evaluator
/// declines is left out, and its draw is refused by name.
pub(super) fn fill(m: &dyn GuestMemory, tags: u32, models: &mut [ModelSections]) {
    for (frame, _, sections) in models {
        let Some(lighting) = frame.lighting.as_mut() else { continue };
        let shaders: Vec<u32> = sections.iter().flat_map(|s| &s.parts).map(|part| part.shader).collect();
        give(m, tags, &shaders, lighting);
    }
}

/// Gives `lighting` the function values of the names the properties of
/// `shaders` read: the object's values at `m`, which holds its body and the
/// tags. A lighting whose callback is not `0x000be8b0` keeps none, as does
/// one whose shaders name none. The first person's arms and weapon take
/// theirs here too (`viewmodels::extract`): their parts' shaders animate by
/// the same names.
pub(super) fn give(m: &dyn GuestMemory, tags: u32, shaders: &[u32], lighting: &mut frame_scene::Lighting) {
    if lighting.word(4) != CALLBACK {
        return;
    }
    let mut wanted = Vec::new();
    for &shader in shaders {
        names(m, tags, shader, &mut wanted);
    }
    if wanted.is_empty() {
        return;
    }
    lighting.functions = evaluate(m, lighting.word(0), &wanted);
}

/// `bab40`'s value of `name` for `object` (0 when it answers false), the
/// scripted override included: the export function of a model's
/// `function` attachment (`0x0004c043`). `Err` names why the evaluator
/// declines.
pub(super) fn value(m: &dyn GuestMemory, object: u32, name: u32) -> std::result::Result<f32, &'static str> {
    function_answer(&Read(m), ENV, object, name)
}

/// The tag group a tag instance names (`+0`, the group code as a `u32`).
const WEAP: u32 = u32::from_be_bytes(*b"weap");

/// A weapon object's function values for Halo 3 materials, by Halo 2's
/// names ([`frame_scene::object::WEAPON_INPUTS`]), as its own shaders would read them; empty
/// for an object that is no weapon (docs/games/h3/materials.md, "Map
/// frames" and "Meters"). Read on the game thread, into the object's
/// record ([`frame_scene::ObjectRecord::functions`]).
pub(super) fn weapon(m: &dyn GuestMemory, handle: u32) -> FunctionValues {
    let mut values = FunctionValues::default();
    let is_weapon = || -> Option<bool> {
        let objects = Pool::read(m, ptr(m, OBJECTS).ok()?, 12).ok()?;
        let datum = m.u32(objects.body(m, handle).ok()?).ok()?;
        let tags = ptr(m, TAGS).ok()?;
        Some(datum != NONE && m.u32(at(tags, (datum & 0xffff) * 16).ok()?).ok()? == WEAP)
    };
    if is_weapon() == Some(true) {
        evaluate_into(m, handle, &frame_scene::object::WEAPON_INPUTS, &mut values);
    }
    values
}

/// `names`' values for `object`, and the zero name every provider read of
/// a property without a range input asks.
fn evaluate(m: &dyn GuestMemory, object: u32, names: &[u32]) -> FunctionValues {
    let mut values = FunctionValues::default();
    let all: Vec<u32> = std::iter::once(0).chain(names.iter().copied()).collect();
    evaluate_into(m, object, &all, &mut values);
    values
}

/// Adds each of `names`' values for `object` to `values`.
fn evaluate_into(m: &dyn GuestMemory, object: u32, names: &[u32], values: &mut FunctionValues) {
    let mem = Read(m);
    for &name in names {
        match function_answer(&mem, ENV, object, name) {
            Ok(value) => {
                values.insert(name, value);
            }
            // Said once a run for the name and reason: the draws that read
            // it are refused by name (`animated constants: object_animation`).
            Err(why) => {
                if logging::once::first(format_args!("object function declined\0{name:#x}\0{why}")) {
                    logging::warn!(target: "object_functions", "name {name:#010x} declined: {why}");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat memory over a few words.
    struct Words(Vec<(u32, u32)>);

    impl GuestMemory for Words {
        fn read(&self, addr: u32, buf: &mut [u8]) -> std::result::Result<(), MemFault> {
            let len = buf.len() as u32;
            for (i, b) in buf.iter_mut().enumerate() {
                let at = addr + i as u32;
                let word = self.0.iter().find(|(a, _)| *a == at & !3).ok_or(MemFault { addr, len, write: false })?;
                *b = word.1.to_le_bytes()[(at & 3) as usize];
            }
            Ok(())
        }
        fn write(&mut self, addr: u32, _: &[u8]) -> std::result::Result<(), MemFault> {
            Err(MemFault { addr, len: 0, write: true })
        }
    }

    /// Tag table at 0x1000 (entry 16 bytes: datum at +4, address at +8),
    /// a shader at 0x2000 whose postprocess (0x3000) has three
    /// properties: object inputs 7 and 9 (range input 0, then 9), and a
    /// game-time one with range input 7.
    fn memory() -> Words {
        let mut w = vec![
            (0x1000 + 4, 0x8000_0000),
            (0x1000 + 8, 0x2000),
            (0x2000 + POSTPROCESS, 1),
            (0x2000 + POSTPROCESS + 4, 0x3000),
            (0x3000 + PROPERTIES, 3),
            (0x3000 + PROPERTIES + 4, 0x4000),
        ];
        for (i, (input, input_a)) in [(7, 0), (9, 9), (0, 7)].into_iter().enumerate() {
            w.push((0x4000 + i as u32 * PROPERTY_STRIDE, input));
            w.push((0x4000 + i as u32 * PROPERTY_STRIDE + 4, input_a));
        }
        Words(w)
    }

    #[test]
    fn the_setups_float_state_is_one_the_evaluator_answers_in() {
        assert!(sim_core::det::fast_env(ENV.mxcsr), "{:#x}", ENV.mxcsr);
        assert_eq!(ENV.mxcsr & !0x20, 0x1f80, "the setup's MXCSR with only the precision flag added");
    }

    #[test]
    fn a_shaders_object_function_inputs_are_its_names() {
        let mut out = Vec::new();
        names(&memory(), 0x1000, 0x8000_0000, &mut out);
        assert_eq!(out, [7, 9], "each distinct non-zero input or range input, once");
    }

    #[test]
    fn a_shader_that_does_not_read_names_nothing() {
        let mut out = Vec::new();
        names(&memory(), 0x1000, 0x8000_0001, &mut out);
        names(&Words(Vec::new()), 0x1000, 0x8000_0000, &mut out);
        assert!(out.is_empty());
    }
}
