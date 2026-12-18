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
//!
//! The frame path's walk evaluates nothing: the evaluator reads the
//! game's state (game time, globals, script values, device groups), so
//! the sim evaluates each published object's names at publish
//! (`publish_answers::functions`) and the walk takes the names its parts'
//! shaders read from those answers ([`fill`] with the records). The names
//! published are a superset of the walk's: every shader the object's
//! records can draw with (`publish_answers::object_shaders`).

use ::sim_objects::functions::evaluator::{Env, Memory};
use engine::sim_objects::functions::library::function_answer;
use frame_scene::{FunctionAnswer, FunctionValues, ObjectRecords};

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
pub(super) const ENV: Env = Env { mxcsr: 0x1fa0, x87_control: 0x027f, x87_ready: true };

/// Guest memory as the evaluator reads it.
pub(super) struct Read<'a>(pub &'a dyn GuestMemory);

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
/// blocks do not read names none. Whether the shader has an animated
/// property at all: `0x0001b230` asks the callback for each one's input
/// and range input even when they are 0 (`0x0001b25d`, `0x0001b272`),
/// so such a shader reads the zero name whatever names it carries.
pub(super) fn names(m: &dyn GuestMemory, tags: u32, shader: u32, out: &mut Vec<u32>) -> bool {
    let mut animated = false;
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
        animated = true;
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
    animated
}

/// Gives each model's lighting the function values of the names its
/// parts' shaders read. Without a part (the display views) or with a
/// lighting whose callback is not `0x000be8b0`, the table stays empty and
/// the draws read game-time properties only. A name the evaluator
/// declines is left out, and its draw is refused by name.
///
/// `published`: the frame path's records. The values are then the
/// answers the sim published for the lighting's object
/// (`publish_answers::functions`), never the evaluator's, and `m` gives the
/// shaders' tags only; a name the sim declined or did not publish is left
/// out (logged once).
pub(super) fn fill(m: &dyn GuestMemory, tags: u32, published: Option<&ObjectRecords>, models: &mut [ModelSections]) {
    for (frame, _, sections) in models {
        let Some(lighting) = frame.lighting.as_mut() else { continue };
        let shaders: Vec<u32> = sections.iter().flat_map(|s| &s.parts).map(|part| part.shader).collect();
        let Some(records) = published else {
            give(m, tags, &shaders, lighting);
            continue;
        };
        if lighting.word(4) != CALLBACK {
            continue;
        }
        let Some(wanted) = read_names(m, tags, &shaders) else { continue };
        let object = lighting.word(0);
        lighting.functions = take(records, object, &wanted);
    }
}

/// `names`' values for `object` from what the sim published, and the zero
/// name, as [`evaluate`] gives them.
fn take(records: &ObjectRecords, object: u32, names: &[u32]) -> FunctionValues {
    let mut values = FunctionValues::default();
    let published = records.functions(object);
    for &name in std::iter::once(&0).chain(names) {
        match published.and_then(|f| f.get(name)) {
            Some(FunctionAnswer::Value(value)) => {
                values.insert(name, value);
            }
            Some(FunctionAnswer::Declined(why)) => {
                if logging::once::first(format_args!("object function declined\0{name:#x}\0{why}")) {
                    logging::warn!(target: "object_functions", "name {name:#010x} declined: {why}");
                }
            }
            None => {
                if logging::once::first(format_args!("object function unpublished\0{name:#x}")) {
                    logging::warn!(
                        target: "object_functions",
                        "name {name:#010x} of {object:#010x}: not published with the object (a shader the publish did not name)"
                    );
                }
            }
        }
    }
    values
}

/// The function overlay's value of `name` on the frame path: the answer
/// the sim published for `object`. `Err` names why there is none.
pub(super) fn published_value(records: &ObjectRecords, object: u32, name: u32) -> std::result::Result<f32, &'static str> {
    match records.functions(object).and_then(|f| f.get(name)) {
        Some(FunctionAnswer::Value(value)) => Ok(value),
        Some(FunctionAnswer::Declined(why)) => Err(why),
        None => Err("not published"),
    }
}

/// Gives `lighting` the function values of the names the properties of
/// `shaders` read: the object's values at `m`, which holds its body and the
/// tags. A lighting whose callback is not `0x000be8b0` keeps none, as does
/// one whose shaders animate nothing ([`read_names`]). The first person's
/// arms and weapon take theirs here too (`viewmodels::extract`): their
/// parts' shaders animate by the same names. Returns the names, which the
/// Jackal shield's draw drives ([`drive`]).
pub(super) fn give(m: &dyn GuestMemory, tags: u32, shaders: &[u32], lighting: &mut frame_scene::Lighting) -> Vec<u32> {
    let Some(wanted) = read_names(m, tags, shaders) else { return Vec::new() };
    if lighting.word(4) == CALLBACK {
        lighting.functions = evaluate(m, lighting.word(0), &wanted);
    }
    wanted
}

/// The names the properties of `shaders` read ([`names`]), or `None`
/// when none of them has an animated property. A shader that animates
/// by game time alone gives an empty list, not `None`: each of its
/// properties still asks the callback for its range input, the zero
/// name, which a ranged curve blends by, so its lighting takes the zero
/// name's value ([`evaluate`], [`take`]).
fn read_names(m: &dyn GuestMemory, tags: u32, shaders: &[u32]) -> Option<Vec<u32>> {
    let mut wanted = Vec::new();
    let mut animated = false;
    for &shader in shaders {
        animated |= names(m, tags, shader, &mut wanted);
    }
    animated.then_some(wanted)
}

/// Sets every name in `wanted` (the names the shield's shaders read, as
/// [`give`] returns them) to `parameter`: the Jackal shield's energy
/// shader reads its charge (raised by a hit flash) as its object function,
/// so the shield's draw states it instead of the evaluator's answer. The
/// zero name keeps its value.
pub(super) fn drive(wanted: &[u32], lighting: &mut frame_scene::Lighting, parameter: f32) {
    lighting.functions = driven(&lighting.functions, wanted, parameter);
}

fn driven(old: &FunctionValues, wanted: &[u32], parameter: f32) -> FunctionValues {
    let mut values = FunctionValues::default();
    values.insert(0, old.get(0).unwrap_or(0.));
    for &name in wanted {
        values.insert(name, parameter);
    }
    values
}

/// `bab40`'s value of `name` for `object` (0 when it answers false), the
/// scripted override included: the export function of a model's
/// `function` attachment (`0x0004c043`). `Err` names why the evaluator
/// declines.
pub(super) fn value(m: &dyn GuestMemory, object: u32, name: u32) -> std::result::Result<f32, &'static str> {
    function_answer(&Read(m), ENV, object, name)
}

/// `names`' values for `object`, and the zero name every provider read of
/// a property without a range input asks.
pub(super) fn evaluate(m: &dyn GuestMemory, object: u32, names: &[u32]) -> FunctionValues {
    let mem = Read(m);
    let mut values = FunctionValues::default();
    for &name in std::iter::once(&0).chain(names) {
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
    values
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
        // Tag entry 2: a shader (0x5000) whose one property is driven by
        // game time with no range input name.
        w.extend([
            (0x1020 + 4, GAME_TIME_ONLY),
            (0x1020 + 8, 0x5000),
            (0x5000 + POSTPROCESS, 1),
            (0x5000 + POSTPROCESS + 4, 0x6000),
            (0x6000 + PROPERTIES, 1),
            (0x6000 + PROPERTIES + 4, 0x7000),
            (0x7000, 0),
            (0x7000 + 4, 0),
        ]);
        Words(w)
    }

    /// The shader of [`memory`]'s tag entry 2.
    const GAME_TIME_ONLY: u32 = 0x8000_0002;

    /// A shader that animates by game time alone names nothing, yet its
    /// property asks the callback for its range input, the zero name
    /// (`0x0001b272`): its object takes the zero name's value, where a
    /// shader with no animated property takes none.
    #[test]
    fn a_shader_animated_by_game_time_alone_still_reads_the_zero_name() {
        let mut out = Vec::new();
        assert!(names(&memory(), 0x1000, GAME_TIME_ONLY, &mut out));
        assert!(out.is_empty());
        assert!(!names(&memory(), 0x1000, 0x8000_0001, &mut out), "no such shader: nothing animated");
        assert_eq!(read_names(&memory(), 0x1000, &[GAME_TIME_ONLY]), Some(Vec::new()));
        assert_eq!(read_names(&memory(), 0x1000, &[0x8000_0001]), None);
        assert_eq!(read_names(&memory(), 0x1000, &[GAME_TIME_ONLY, 0x8000_0000]), Some(vec![7, 9]));
        let values = take(&published(), OBJECT, &[]);
        assert_eq!(values.get(0), Some(1.0), "the zero name, published for every object");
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
    fn a_driven_shield_reads_the_charge_under_every_name_its_shader_asks() {
        let mut names_read = Vec::new();
        names(&memory(), 0x1000, 0x8000_0000, &mut names_read);
        let mut old = FunctionValues::default();
        old.insert(0, 0.75);
        old.insert(7, 0.1);
        let v = driven(&old, &names_read, 0.4);
        assert_eq!((v.get(0), v.get(7), v.get(9)), (Some(0.75), Some(0.4), Some(0.4)));
    }

    #[test]
    fn a_shader_that_does_not_read_names_nothing() {
        let mut out = Vec::new();
        names(&memory(), 0x1000, 0x8000_0001, &mut out);
        names(&Words(Vec::new()), 0x1000, 0x8000_0000, &mut out);
        assert!(out.is_empty());
    }

    const OBJECT: u32 = 0x7100_0004;

    fn published() -> ObjectRecords {
        let answers = frame_scene::ObjectFunctions::new(vec![
            (0, FunctionAnswer::Value(1.0)),
            (7, FunctionAnswer::Value(0.5)),
            (9, FunctionAnswer::Declined("script")),
            (11, FunctionAnswer::Value(0.75)),
        ]);
        ObjectRecords::new(frame_scene::ViewRecord::default(), Vec::new()).with_functions(vec![(OBJECT, answers)])
    }

    /// The frame path's walk takes each name its parts' shaders read, and
    /// the zero name, from what the sim published: a value as published,
    /// a declined name left out, a name the sim did not publish left out,
    /// and a published name no shader reads not given.
    #[test]
    fn the_frame_paths_values_are_the_published_answers_not_the_evaluators() {
        let mut wanted = Vec::new();
        names(&memory(), 0x1000, 0x8000_0000, &mut wanted);
        wanted.push(13);
        let values = take(&published(), OBJECT, &wanted);
        assert_eq!(values.get(0), Some(1.0));
        assert_eq!(values.get(7), Some(0.5));
        assert_eq!(values.get(9), None, "declined at publish");
        assert_eq!(values.get(13), None, "not published");
        assert_eq!(values.get(11), None, "published, but no part's shader reads it");
        assert!(take(&published(), OBJECT + 1, &wanted).is_empty(), "an object published without answers");
    }

    #[test]
    fn the_function_overlays_value_on_the_frame_path_is_the_published_answer() {
        assert_eq!(published_value(&published(), OBJECT, 7), Ok(0.5));
        assert_eq!(published_value(&published(), OBJECT, 9), Err("script"));
        assert_eq!(published_value(&published(), OBJECT, 13), Err("not published"));
        assert_eq!(published_value(&published(), OBJECT + 1, 7), Err("not published"));
    }
}
