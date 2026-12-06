//! `H1Look`: what a Halo 1 shader tag draws as (docs/engine/native-render/h1-shaders.md,
//! "Where the family plugs in"). It sits beside the translated path's
//! `PassLook` as a second kind of material at the point a batch gets its
//! pipeline, and reuses [`PassState`], the batch and lightmap binding and
//! the slot order.
//!
//! Every group's look is the placeholder ([`Family::Placeholder`]) until
//! its family slice builds it; a group drawn so logs once
//! ([`placeholder`]), never panics.

use tags::material::H1Group;
use map::TagId;

use super::blend::{Blend, FadeMode};
use super::pipeline::PipelineKey;
use native_render::pass_state::PassState;

/// The program a look runs. Each family slice adds its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Family {
    /// The base map times the lightmap or vertex light, under the group's
    /// blend.
    Placeholder,
    /// `spla`: `plasma.wgsl` over two volume maps ([`super::plasma`]).
    Plasma,
}

/// Where the part is drawn from, which chooses the sort class a
/// transparent takes so Halo 1 and Halo 2 transparents interleave by depth
/// (docs/engine/native-render/world/native-transparents.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A structure cluster or a placed instance.
    World,
    /// An object's model part.
    Object,
}

/// Halo 2's sort class of a world transparent or an object transparent
/// (the `class` word of `transparent_sort::form_keys`' items). The values
/// are the translated path's, so the two lists sort as one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SortClass {
    World,
    Object,
}

/// What a bitmap of a look is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Base,
    /// A plasma's first and second noise volume.
    NoiseA,
    NoiseB,
}

/// The per-batch uniform block a family program reads. Its layout is the
/// family's own; the placeholder's is `placeholder.wgsl`'s `Batch`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Uniforms {
    pub flags: [f32; 4],
}

/// One Halo 1 material's look.
#[derive(Clone, Debug, PartialEq)]
pub struct H1Look {
    pub group: H1Group,
    pub tag: TagId,
    pub family: Family,
    /// The frame slot the part's draws land in.
    pub slot: frame_types::Slot,
    /// `Some` for a transparent: the class of its sort key.
    pub sort: Option<SortClass>,
    pub state: PassState,
    pub blend: Option<Blend>,
    pub fade: FadeMode,
    /// The bitmaps by role, as the tag names them (empty until a family
    /// reads them).
    pub bitmaps: Vec<(Role, TagId)>,
    pub uniforms: Uniforms,
    /// A plasma's numbers (`Family::Plasma`).
    pub plasma: Option<h1_contract::shaders::plasma::Params>,
    /// What the pipeline is cached by.
    pub key: PipelineKey,
}

/// What a transparent look adds to the transparent list
/// (`render_bridge::native_scene_lists::transparents`): the slot its draws
/// land in and the class of its sort key, so Halo 1 and Halo 2 transparents
/// sort as one list by depth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransparentEntry {
    pub slot: frame_types::Slot,
    pub class: SortClass,
}

impl H1Look {
    /// The transparent-list entry of this look, `None` for an opaque one
    /// (`senv`, `soso`), which draws in its own slot unsorted.
    pub fn transparent_entry(&self) -> Option<TransparentEntry> {
        self.sort.map(|class| TransparentEntry { slot: self.slot, class })
    }
}

/// The look of a shader tag of `group`. `before_water` is the tag's flag to
/// draw before the water (the `AfterLights` slot).
pub fn look(group: H1Group, tag: TagId, origin: Origin, before_water: bool) -> H1Look {
    let transparent = group.transparent();
    let blend = transparent.then_some(Blend::AlphaBlend);
    let slot = match (transparent, before_water) {
        (false, _) => frame_types::Slot::Opaque,
        (true, true) => frame_types::Slot::AfterLights,
        (true, false) => frame_types::Slot::Transparents,
    };
    let sort = transparent.then_some(match origin {
        Origin::World => SortClass::World,
        Origin::Object => SortClass::Object,
    });
    let state = PassState {
        blend: blend.map(super::blend::state),
        blend_constant: wgpu::Color::BLACK,
        color_writes: wgpu::ColorWrites::ALL,
        // Transparents read depth and never write it; opaques write it.
        depth_write: !transparent,
        depth_compare: wgpu::CompareFunction::LessEqual,
        // Two-sided: cull off. **S** that opaque Halo 1 surfaces cull
        // back faces; a family slice settles it from the executable.
        primitive: wgpu::PrimitiveState::default(),
        // senv and soso are opaque with an alpha test; the placeholder
        // reads no reference, so it tests none.
        alpha_test: None,
        stencil: None,
        depth_offset: None,
    };
    let flags = [0.0, blend.map_or(0.0, |b| b.code() as f32), -1.0, f32::from(u8::from(transparent))];
    let family = Family::Placeholder;
    let key = PipelineKey::new(family, &state, blend, transparent);
    H1Look {
        group,
        tag,
        family,
        slot,
        sort,
        state,
        blend,
        fade: FadeMode::None,
        bitmaps: Vec::new(),
        uniforms: Uniforms { flags },
        plasma: None,
        key,
    }
}

/// [`look`], logging once per group that it draws as the placeholder.
pub fn placeholder(group: H1Group, tag: TagId, origin: Origin, before_water: bool) -> H1Look {
    logging::warn_once!(
        target: "native_render",
        "halo 1 {}: no native family yet; it draws as the placeholder (base map times light)",
        group.name()
    );
    look(group, tag, origin, before_water)
}

/// The Halo 1 look of an object material whose shader tag names one of the
/// nine groups, `None` for any other tag (a Halo 2 material resolves through
/// [`tags::material::ShaderLibrary::material`], unchanged). `before_water` is
/// the tag's flag to draw before the water. A group whose family is built
/// (`spla`: [`super::plasma::look`], from the tag's own bytes) gets its
/// look; any other logs once per group that the look is the placeholder
/// ([`placeholder`]). Never panics.
pub fn object_look(lib: &tags::material::ShaderLibrary, shader: TagId, before_water: bool) -> Option<H1Look> {
    let Ok(tags::material::Drawn::Halo1 { group, tag }) = lib.drawn(shader) else { return None };
    if group == H1Group::Spla
        && let Some(root) = lib.h1_bytes(tag, h1_contract::shaders::plasma::ROOT_LEN)
        && let Some(plasma) = super::plasma::look(tag, Origin::Object, before_water, root)
    {
        return Some(plasma);
    }
    Some(placeholder(group, tag, Origin::Object, before_water))
}
