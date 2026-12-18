//! The particle model stage's plan (docs/engine/native-render/objects/native-particles.md,
//! "Particle models"): a sorted particle location whose definition is a
//! `PRTM`, its particles placed by the walk (`render_bridge::native_particle_walk::walk_model`),
//! as the decorator stage's instanced draws.
//!
//! The guest's draw `0x00224db0` begins the model's `shad` at detail level
//! 0, layer 15, pass 0 (the location's draw passes 0), implementation 1
//! (`0x0001bbf0` at `0x00224f20`), loads that implementation's `vrtx`
//! program of classification 1 (`0x0001c590` at `0x00224eaf`, `push 1`),
//! binds the model's one stream (`[model + 0x9c]`, `0x0001c620`) and walks
//! the location's particles with the callback `0x00224fd0`, which per
//! particle sets `v12..v14` (the placement's rows, `SET_VERTEX_DATA4F` at
//! methods `0x1ac0`, `0x1ad0`, `0x1ae0`), the tint to the program's input
//! of semantic `0xe` (`0x00224f29`..`0x00224f49`; none when the program
//! has no such input) and draws the particle's part
//! (`DrawIndexedVertices(TRIANGLELIST)` over the model's index block).
//!
//! The decorator stage draws the same shape: a model's triangle list over
//! one stream with `v11..v15` per instance (`crate::decorators`). A run of
//! consecutive particles of one model, part and shader is one instanced
//! draw ([`plan`]); joining only neighbours keeps the guest's order.

use crate::decorators::{Batch, Material, Plan};
use frame_scene::Row;
use frame_scene::decorator::{FIRST_REGISTER, REGISTERS};

/// The layer the draw begins the shader in: the sorted handler's
/// (`0x00173c9c`), the transparent layer.
pub const LAYER: u8 = crate::layer_items::TRANSPARENT_LAYER;
/// The pass the sorted handler's draw passes (its fourth argument, 0).
pub const PASS: u8 = 0;
/// The detail level the draw begins the shader at (`push 0` at `0x00224f1e`).
pub const LOD: u8 = 0;
/// The implementation the draw begins and whose `vrtx` it loads
/// (`push 1` at `0x00224f1a`; the record at `+0x132`, `0x00224e5d`).
pub const IMPLEMENTATION: usize = 1;
/// The input semantic the callback's tint goes to (`cmp word ptr [ebp], 0Eh`
/// at `0x00224f38`).
pub const TINT_SEMANTIC: u16 = 0xe;
/// `v12..v14`: the rows the callback sets for every particle.
pub const ROWS: [u8; 3] = [12, 13, 14];
/// [`ROWS`] as an input mask (bit `n` for `v<n>`).
pub const ROW_INPUTS: u16 = (1 << 12) | (1 << 13) | (1 << 14);

/// The register of the program's input of semantic [`TINT_SEMANTIC`]
/// (`semantics[n]` is what `v<n>` reads), as the draw finds it: the first
/// such input, `None` when there is none (the draw keeps -1 and the
/// callback writes no tint).
pub fn tint_register(semantics: &[u16]) -> Option<u8> {
    semantics.iter().position(|&s| s == TINT_SEMANTIC).and_then(|n| u8::try_from(n).ok())
}

/// One particle's draw of its model's part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    /// The `PRTM`'s tag data (its guest address, `[draw]`).
    pub model: u32,
    /// The model's `shad` datum (`+0x1c`).
    pub shader: u32,
    /// The part's first index and index count in the model's index block.
    pub first_index: u16,
    pub index_count: u16,
    /// `v12..v14`: the placement's rows, the position in `w`.
    pub rows: [Row; 3],
    /// The tint (red, green, blue, alpha).
    pub tint: Row,
}

/// The decorator stage's material a particle of `model` drawn with
/// `shader` takes: the model as its set, the shader's layer-15 pass 0 at
/// detail level 0.
pub fn material(model: u32, shader: u32) -> Material {
    Material { set: model, shader, variant: LOD, pass: PASS, layer: LAYER }
}

/// `v11..v15` of one instance: the rows in `v12..v14`, the tint in its
/// register `tint` when it is one of them, the rest zero (the program does
/// not read them: `decorators_load::compile_particle_model`).
pub fn registers(p: &Placed, tint: Option<u8>) -> [Row; REGISTERS] {
    let mut out = [[0.0; 4]; REGISTERS];
    for (row, register) in p.rows.iter().zip(ROWS) {
        out[usize::from(register - FIRST_REGISTER)] = *row;
    }
    if let Some(r) = tint.filter(|r| (FIRST_REGISTER..FIRST_REGISTER + REGISTERS as u8).contains(r)) {
        out[usize::from(r - FIRST_REGISTER)] = p.tint;
    }
    out
}

/// `placed`, in order, as instanced draws: those whose material `has`
/// accepts (counted in [`Plan::refused`] otherwise), each with the tint
/// register `tint` gives its material. Neighbours of one material and
/// part join one batch. `c[53]` is not the draw's: each batch's is zero
/// and the program reads none.
pub fn plan(placed: &[Placed], has: impl Fn(&Material) -> bool, tint: impl Fn(&Material) -> Option<u8>) -> Plan {
    let mut out = Plan::default();
    for (k, p) in placed.iter().enumerate() {
        let material = material(p.model, p.shader);
        if !has(&material) {
            out.refused += 1;
            continue;
        }
        let n = out.instances.len() as u32;
        out.instances.push(registers(p, tint(&material)));
        out.spheres.push([0.0, 0.0, 0.0, f32::INFINITY]);
        out.slots.push(k as u32);
        let (first_index, index_count) = (u32::from(p.first_index), u32::from(p.index_count));
        match out.batches.last_mut() {
            Some(b) if b.material == material && b.first_index == first_index && b.index_count == index_count && b.instances.end == n => {
                b.instances.end = n + 1;
            }
            _ => out.batches.push(Batch { material, lod_constant: [0.0; 4], first_index, index_count, instances: n..n + 1 }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn placed(model: u32, first_index: u16, x: f32) -> Placed {
        Placed {
            model,
            shader: 0xe100_0007,
            first_index,
            index_count: 6,
            rows: [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 2.0], [0.0, 0.0, 1.0, 3.0]],
            tint: [0.25, 0.5, 0.75, 1.0],
        }
    }

    #[test]
    fn the_tint_goes_to_the_first_input_of_semantic_0xe() {
        assert_eq!(tint_register(&[0, 1, 0xe, 0xe]), Some(2));
        assert_eq!(tint_register(&[0, 1, 2]), None);
        let mut semantics = vec![0u16; 16];
        semantics[15] = TINT_SEMANTIC;
        assert_eq!(tint_register(&semantics), Some(15));
    }

    #[test]
    fn an_instance_holds_the_rows_in_v12_to_v14_and_the_tint_in_its_register() {
        let p = placed(1, 0, 4.0);
        let r = registers(&p, Some(15));
        assert_eq!(r[0], [0.0; 4], "v11 is not the callback's");
        assert_eq!([r[1], r[2], r[3]], p.rows);
        assert_eq!(r[4], p.tint);
        // No tint input: the callback writes none.
        assert_eq!(registers(&p, None)[4], [0.0; 4]);
        // A register outside the instance buffer is not written here
        // (`compile_particle_model` refuses the program).
        assert_eq!(registers(&p, Some(3)), registers(&p, None));
    }

    #[test]
    fn neighbours_of_one_model_and_part_join_in_the_guests_order() {
        let frame = [placed(1, 0, 1.0), placed(1, 0, 2.0), placed(1, 6, 3.0), placed(2, 0, 4.0), placed(1, 0, 5.0), placed(3, 0, 6.0)];
        let p = plan(&frame, |m| m.set != 3, |_| Some(15));
        let runs: Vec<(u32, u32, std::ops::Range<u32>)> = p.batches.iter().map(|b| (b.material.set, b.first_index, b.instances.clone())).collect();
        assert_eq!(runs, [(1, 0, 0..2), (1, 6, 2..3), (2, 0, 3..4), (1, 0, 4..5)]);
        assert_eq!(p.refused, 1);
        assert_eq!(p.slots, [0, 1, 2, 3, 4]);
        assert_eq!(p.instances.iter().map(|r| r[1][3]).collect::<Vec<_>>(), [1.0, 2.0, 3.0, 4.0, 5.0]);
        assert!(p.batches.iter().all(|b| b.material.layer == LAYER && b.material.pass == PASS && b.lod_constant == [0.0; 4]));
        assert!(p.camera.is_none(), "every instance draws: the walk placed only what the location keeps");
    }

    #[test]
    fn the_row_inputs_are_v12_to_v14() {
        assert_eq!(ROW_INPUTS, 0x7000);
        assert_eq!(ROW_INPUTS & crate::decorators::PROVIDED_INPUTS, ROW_INPUTS);
    }
}
