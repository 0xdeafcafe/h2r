//! What the scenario's own data becomes in the native viewport: the flag
//! glyph's tint and the CPU blend classes.
use crate::BlockKind;
use crate::geometry::{Marker, rotation};

/// The authored flag type changes the pennant and the viewport draws it in
/// the tint it is given.
#[test]
fn flag_type_changes_the_pennant_and_the_renderer_uses_its_team_tint() {
    let flag = Marker {
        block: BlockKind::NetgameFlags,
        index: 2,
        position: [2.0, 3.0, -4.0],
        axes: rotation([0.0; 3]),
        scale: 1.0,
        object: None,
    };
    let tint = [0.25, 0.75, 0.5];
    let render = |kind| crate::render::glyph_vertices_styled(&[flag], &[], |_| false, |_| (tint, Some(kind)));
    let source = render(7);
    assert!(source.iter().all(|v| v.color == tint));
    let tip_height = |vertices: &[crate::render::Vertex]| {
        vertices
            .iter()
            .filter(|v| v.position[0] > flag.position[0] + 0.7)
            .map(|v| v.position[2] - flag.position[2])
            .reduce(f32::max)
            .unwrap()
    };
    assert!(tip_height(&render(8)) > tip_height(&source) + 0.4);
}

#[test]
fn cpu_blends_match_the_viewport_translation() {
    use crate::scene::{Blend, blend_of_state};
    use gfx::state::{BlendFactor::*, BlendOp::*, RenderState};

    fn preview_blend(state: &wgpu::BlendState) -> Option<Blend> {
        use wgpu::BlendFactor as F;
        let c = state.color;
        if c.operation != wgpu::BlendOperation::Add {
            return None;
        }
        match (c.src_factor, c.dst_factor) {
            (F::Dst, F::Src) | (F::Src, F::Dst) => Some(Blend::Double),
            (F::Dst, F::Zero) | (F::Zero, F::Src) => Some(Blend::Multiply),
            (F::One | F::SrcAlpha, F::One) => Some(Blend::Additive),
            (F::SrcAlpha, F::OneMinusSrcAlpha) => Some(Blend::Alpha),
            _ => None,
        }
    }

    let factors = [
        Zero,
        One,
        SrcColor,
        InvSrcColor,
        SrcAlpha,
        InvSrcAlpha,
        DestAlpha,
        InvDestAlpha,
        DestColor,
        InvDestColor,
        SrcAlphaSat,
        ConstantColor,
        InvConstantColor,
        ConstantAlpha,
        InvConstantAlpha,
    ];
    for blend_op in [
        Add,
        AddSigned,
        Subtract,
        ReverseSubtract,
        ReverseSubtractSigned,
        Min,
        Max,
    ] {
        for src_blend in factors {
            for dst_blend in factors {
                let state = RenderState {
                    blend_enable: true,
                    blend_op,
                    src_blend,
                    dst_blend,
                    ..Default::default()
                };
                let gpu = gfx::translate::blend_state(&state);
                assert_eq!(
                    blend_of_state(&state),
                    gpu.as_ref().and_then(preview_blend),
                    "{blend_op:?} {src_blend:?} {dst_blend:?}"
                );
            }
        }
    }
}
