//! Shader implementation selection for shadow generation and light accumulation.

pub const CONTEXT_ZERO: u32 = 1;
pub const SPECULAR: u32 = 2;
pub const SHADOW: u32 = 4;
pub const TARGET_10: u32 = 0x10;
pub const SHADOW_B: u32 = 0x20;
pub const DEFINITION_BIT_5: u8 = 0x20;

pub fn colour_mask(flags: u32) -> bool {
    flags & (TARGET_10 | SHADOW_B) == TARGET_10
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShadowGenerationInput {
    Object,
    PassFlags,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum ShadowGeneration {
    ColourMask = 0,
    ObjectDepth = 1,
    StructureDepth = 2,
}

pub fn shadow_generation<E>(
    record_bit_10: bool,
    mut input: impl FnMut(ShadowGenerationInput) -> Result<u32, E>,
) -> Result<Option<ShadowGeneration>, E> {
    Ok(if record_bit_10 {
        None
    } else if input(ShadowGenerationInput::Object)? == 0 {
        Some(ShadowGeneration::StructureDepth)
    } else if colour_mask(input(ShadowGenerationInput::PassFlags)?) {
        Some(ShadowGeneration::ColourMask)
    } else {
        Some(ShadowGeneration::ObjectDepth)
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DiffuseInput {
    DefinitionFlags,
    ShaderInteger,
    ShadowVariant,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum DiffuseImplementation {
    SpecularInput = 0,
    Spherical = 1,
    Shadow = 2,
    Default = 3,
    DefinitionOverride = 4,
}

pub fn diffuse<E>(
    flags: u32,
    mut input: impl FnMut(DiffuseInput) -> Result<u8, E>,
) -> Result<DiffuseImplementation, E> {
    Ok(if flags & CONTEXT_ZERO != 0 {
        DiffuseImplementation::Spherical
    } else if input(DiffuseInput::DefinitionFlags)? & DEFINITION_BIT_5 != 0 {
        DiffuseImplementation::DefinitionOverride
    } else if flags & SPECULAR != 0 && input(DiffuseInput::ShaderInteger)? != 0 {
        DiffuseImplementation::SpecularInput
    } else if flags & SHADOW != 0 && input(DiffuseInput::ShadowVariant)? != 0 {
        DiffuseImplementation::Shadow
    } else {
        DiffuseImplementation::Default
    })
}

pub fn specular<E>(
    flags: u32,
    shader_integer_set: impl FnOnce() -> Result<bool, E>,
) -> Result<Option<u32>, E> {
    Ok((has_specular_layer(flags) && shader_integer_set()?).then_some(0))
}

pub fn has_specular_layer(flags: u32) -> bool {
    let both = CONTEXT_ZERO | SPECULAR;
    flags & both == both
}

pub const SHADOW_FALLOFF: u32 = 8;
const EXTENDED_SHADOW: u32 = 0x40;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShadowApplicationInput {
    DefinitionFlags,
    ShaderInteger,
    UseShadow,
    RecordBit10,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShadowApplication {
    SphericalLight,
    NoReceiver,
    DefinitionOverride,
    SpecularInput,
    RecordOverride,
    Extended,
    ColourMask,
    Depth,
    Plain { falloff: bool },
}

impl ShadowApplication {
    pub fn implementation(self) -> Option<usize> {
        match self {
            Self::SphericalLight | Self::NoReceiver => None,
            Self::DefinitionOverride | Self::SpecularInput | Self::RecordOverride => Some(2),
            Self::Extended => Some(6),
            Self::ColourMask => Some(4),
            Self::Depth => Some(3),
            Self::Plain { falloff } => Some(usize::from(falloff)),
        }
    }
}

pub fn shadow_application<E>(
    flags: u32,
    mut input: impl FnMut(ShadowApplicationInput) -> Result<u8, E>,
) -> Result<ShadowApplication, E> {
    use ShadowApplication as Pass;

    Ok(if flags & CONTEXT_ZERO != 0 {
        Pass::SphericalLight
    } else if input(ShadowApplicationInput::DefinitionFlags)? & DEFINITION_BIT_5 != 0 {
        Pass::DefinitionOverride
    } else if flags & SHADOW == 0 || input(ShadowApplicationInput::UseShadow)? == 0 {
        if flags & SPECULAR != 0 && input(ShadowApplicationInput::ShaderInteger)? != 0 {
            Pass::SpecularInput
        } else {
            Pass::NoReceiver
        }
    } else if input(ShadowApplicationInput::RecordBit10)? != 0 {
        Pass::RecordOverride
    } else if flags & EXTENDED_SHADOW != 0 {
        Pass::Extended
    } else if flags & TARGET_10 == 0 {
        Pass::Plain {
            falloff: flags & SHADOW_FALLOFF != 0,
        }
    } else if colour_mask(flags) {
        Pass::ColourMask
    } else {
        Pass::Depth
    })
}
