//! Halo 1's eight framebuffer blend functions as `wgpu::BlendState`, and
//! the fade applied the way each blend needs
//! (docs/rewrites/native-render/h1-shaders.md, "Sorting and transparency").
//!
//! The table is [`state`]; [`fade`] is the reference the WGSL
//! (`common.wgsl`, `h1_fade`) is checked against. The blend functions are
//! the tag fields' own meanings (Halo 1's published tag layouts name the
//! eight), so the factors below are the arithmetic each name states.
//! **S** the alpha channel keeps the target's alpha (`Zero`, `One`): a
//! family slice that reads the executable's alpha write settles it.

/// Halo 1's framebuffer blend function (`schi`, `scex`, `sotr`, `sgla`,
/// `swat`, `smet`, `spla` carry one; an alpha-test-only surface carries none).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Blend {
    AlphaBlend,
    Multiply,
    DoubleMultiply,
    Add,
    Subtract,
    ComponentMin,
    ComponentMax,
    /// Source colour times source alpha, added.
    AlphaMultiplyAdd,
}

impl Blend {
    /// The eight, in the tag enum's order.
    pub const ALL: [Blend; 8] = [
        Blend::AlphaBlend,
        Blend::Multiply,
        Blend::DoubleMultiply,
        Blend::Add,
        Blend::Subtract,
        Blend::ComponentMin,
        Blend::ComponentMax,
        Blend::AlphaMultiplyAdd,
    ];

    /// The index the shader's `h1_fade` takes.
    pub const fn code(self) -> u32 {
        self as u32
    }

    /// The colour a fade moves towards: black for the additive blends,
    /// white for multiply and component min, grey for double multiply.
    /// `None` for the blends fade changes through alpha.
    pub const fn fade_towards(self) -> Option<f32> {
        match self {
            Blend::AlphaBlend => None,
            Blend::Add | Blend::Subtract | Blend::ComponentMax | Blend::AlphaMultiplyAdd => Some(0.0),
            Blend::Multiply | Blend::ComponentMin => Some(1.0),
            Blend::DoubleMultiply => Some(0.5),
        }
    }
}

/// The framebuffer fade mode a tag names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FadeMode {
    None,
    WhenPerpendicular,
    WhenParallel,
}

fn component(operation: wgpu::BlendOperation, src: wgpu::BlendFactor, dst: wgpu::BlendFactor) -> wgpu::BlendComponent {
    wgpu::BlendComponent { src_factor: src, dst_factor: dst, operation }
}

/// The blend state of `blend`: Halo 1's function over the target.
pub fn state(blend: Blend) -> wgpu::BlendState {
    use wgpu::BlendFactor as F;
    use wgpu::BlendOperation as Op;
    let color = match blend {
        Blend::AlphaBlend => component(Op::Add, F::SrcAlpha, F::OneMinusSrcAlpha),
        Blend::Multiply => component(Op::Add, F::Zero, F::Src),
        Blend::DoubleMultiply => component(Op::Add, F::Dst, F::Src),
        Blend::Add => component(Op::Add, F::One, F::One),
        Blend::Subtract => component(Op::ReverseSubtract, F::One, F::One),
        Blend::ComponentMin => component(Op::Min, F::One, F::One),
        Blend::ComponentMax => component(Op::Max, F::One, F::One),
        Blend::AlphaMultiplyAdd => component(Op::Add, F::SrcAlpha, F::One),
    };
    wgpu::BlendState { color, alpha: component(Op::Add, F::Zero, F::One) }
}

/// The fragment `(colour, alpha)` after a fade by `factor` (1 is no fade,
/// 0 is full): alpha for an alpha blend, otherwise the colour towards
/// [`Blend::fade_towards`].
pub fn fade(blend: Blend, colour: [f32; 3], alpha: f32, factor: f32) -> ([f32; 3], f32) {
    match blend.fade_towards() {
        None => (colour, alpha * factor),
        Some(to) => (colour.map(|c| c * factor + to * (1.0 - factor)), alpha),
    }
}

/// The factor a fade mode gives from `cos`, the absolute cosine of the
/// angle between the view direction and the surface normal. **S** the
/// executable's exact curve is the family slices' to confirm; this is the
/// linear ramp the mode names.
pub fn fade_factor(mode: FadeMode, cos: f32) -> f32 {
    let c = cos.clamp(0.0, 1.0);
    match mode {
        FadeMode::None => 1.0,
        FadeMode::WhenPerpendicular => c,
        FadeMode::WhenParallel => 1.0 - c,
    }
}
