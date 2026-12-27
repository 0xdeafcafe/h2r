//! What a particle's draw takes from its `prt3`'s shader template and
//! compiled shader (docs/engine/native-render/objects/native-particles.md,
//! "Templates"): the blend, the constants and the bitmap's image. The game's
//! particle walk and Studio's Effect screen build a system from the same
//! three, so a process with no game, or a page, draws it as the game does.

use std::sync::Mutex;

use guest_layout::memory::GuestMemory;
use native_render::particle_compute::Blend;
use native_render::particle_system::{Look, orientation};

/// A particle template the draw matches exactly
/// (docs/engine/native-render/objects/native-particles.md, "Templates"):
/// the blend it draws with, and what its implementation 0's bindings
/// (the `stem`'s compiled postprocess) take from the `prt3`'s own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Template {
    pub name: &'static str,
    pub blend: Blend,
    /// Vector 0 to `c[18]` whole (binding `0x01b0`, the sprite window's
    /// scale and offset).
    pub window: bool,
    /// Vector 1's `w` to the vertex default `v15.w` (`0x1c6f`, the axis
    /// classes' edge fade).
    pub edge: bool,
    /// Colour 0's alpha to the final combiner's `c0.a` (`0x0200`, lane
    /// mask 3: `0x467068`'s alpha).
    pub tint: bool,
    /// The pass bump-maps the frame (engine texture 23) by a matrix the
    /// `prt3`'s stage-state animations drive: [`Look::bump`] from
    /// `particle_material::bump_matrix`, not `look`'s constants.
    pub bump: bool,
}

/// The bindings of a template: `c[18]` and `v15.w` both, `c[18]` alone,
/// or none.
#[derive(Clone, Copy)]
enum Vectors {
    Both,
    Window,
    None,
}

const fn row(name: &'static str, blend: Blend, vectors: Vectors, tint: bool) -> Template {
    let (window, edge) = match vectors {
        Vectors::Both => (true, true),
        Vectors::Window => (true, false),
        Vectors::None => (false, false),
    };
    Template { name, blend, window, edge, tint, bump: false }
}

/// The templates the draw matches, one a [`Blend`], from the disc's
/// `stem` bindings (docs/engine/native-render/notes/2026-11-28-particle-routines.md).
pub const TEMPLATES: [Template; 8] = [
    row("shaders\\shader_templates\\transparent\\particle_alpha_blend", Blend::Alpha, Vectors::Both, false),
    row("shaders\\shader_templates\\transparent\\particle_additive", Blend::Additive, Vectors::Both, false),
    row("shaders\\shader_templates\\transparent\\particle_alpha_multiply_add", Blend::MultiplyAdd, Vectors::Both, false),
    row(
        "shaders\\shader_templates\\transparent\\particle_alpha_test_no_lighting_fixed_for_glass",
        Blend::Glass,
        Vectors::None,
        false,
    ),
    row("shaders\\shader_templates\\transparent\\particle_additive_tint", Blend::AdditiveTint, Vectors::Both, true),
    row("shaders\\shader_templates\\transparent\\particle_alpha_test_no_lighting", Blend::AlphaTest, Vectors::Window, false),
    row("shaders\\shader_templates\\transparent\\particle_alpha_blend_tint", Blend::AlphaTint, Vectors::Both, false),
    Template {
        bump: true,
        ..row("shaders\\shader_templates\\particle\\particle_alpha_blend_distortion", Blend::Distortion, Vectors::None, false)
    },
];

/// The `prt3`'s compiled shader (`+0x8c`, element 0 of 0x7c bytes) and,
/// in it, the blocks the template's bindings read (defs/prt3.txt).
mod postprocess {
    pub const BLOCK: u32 = 0x8c;
    pub const COLOURS: u32 = 0xc;
    pub const VECTORS: u32 = 0x14;
    pub const ANIMATIONS: u32 = 0x54;
    pub const BITMAPS: u32 = 0x4;
    pub const PARAMETER_BITMAPS: u32 = 0x5c;
}

/// `c[18]` as the draw takes it: the window as the sprite gives it
/// (every disc `prt3` of a matched template holds it).
const UV_IDENTITY: [f32; 4] = [1.0, 1.0, 0.0, 0.0];

/// The draw's [`Look`] for the `prt3` at `definition` of class
/// `orientation`, drawn with `template`: the values its bindings take
/// from the tag's compiled shader. A value the draw needs and cannot
/// read is refused by name: `no_postprocess`, `animated_constants` (an
/// animation block, which would drive them), `uv_transform` (vector 0 not
/// the identity, which the draw does not apply), `vector_missing`,
/// `colour_missing`, `edge_fade_unbound` (an axis class under a template
/// that binds no `v15`), or `tag_unread`.
pub fn look(m: &dyn GuestMemory, definition: u32, template: &Template, class: u32) -> Result<Look, &'static str> {
    let unread = |_| "tag_unread";
    let block = |at: u32| -> Result<(u32, u32), &'static str> {
        Ok((m.u32(at).map_err(unread)?, m.u32(at.wrapping_add(4)).map_err(unread)?))
    };
    let mut look = Look { orientation: class, ..Look::default() };
    let axis = class != orientation::VIEW;
    if axis && !template.edge {
        return Err("edge_fade_unbound");
    }
    let (count, pp) = block(definition.wrapping_add(postprocess::BLOCK))?;
    if count == 0 {
        // Nothing to bind: only a draw that reads none of it goes on.
        return if axis || template.tint { Err("no_postprocess") } else { Ok(look) };
    }
    // A bump-mapped pass's animations are its stage states, which
    // `bump_matrix` samples; any other template's would drive its constants.
    if !template.bump && block(pp.wrapping_add(postprocess::ANIMATIONS))?.0 != 0 {
        return Err("animated_constants");
    }
    if template.window {
        let (count, at) = block(pp.wrapping_add(postprocess::VECTORS))?;
        let vector = |i: u32| -> Result<[f32; 4], &'static str> {
            if i >= count {
                return Err("vector_missing");
            }
            let v = at.wrapping_add(16 * i);
            let mut out = [0.0; 4];
            for (k, o) in out.iter_mut().enumerate() {
                *o = f32::from_bits(m.u32(v.wrapping_add(4 * k as u32)).map_err(unread)?);
            }
            Ok(out)
        };
        if vector(0)? != UV_IDENTITY {
            return Err("uv_transform");
        }
        if axis {
            look.edge_fade = vector(1)?[3];
        }
    }
    if template.tint {
        let (count, at) = block(pp.wrapping_add(postprocess::COLOURS))?;
        if count == 0 {
            return Err("colour_missing");
        }
        look.tint_mix = (m.u32(at).map_err(unread)? >> 24) as f32 / 255.0;
    }
    Ok(look)
}

/// The template named `name`. Another template is refused by its name's
/// last part (`template_<part>`), one with no name as `template_unnamed`.
pub fn template(name: Option<&str>) -> Result<&'static Template, &'static str> {
    let name = name.ok_or("template_unnamed")?;
    TEMPLATES.iter().find(|t| name.eq_ignore_ascii_case(t.name)).ok_or_else(|| refused_template(name))
}

/// The blend of a particle drawn with the template named `name`, or
/// [`template`]'s refusal.
pub fn blend(name: Option<&str>) -> Result<Blend, &'static str> {
    template(name).map(|t| t.blend)
}

/// `template_<the name's last path part>`, lowercase, made once a name
/// for the process: a refusal is a `&'static str` and the disc has a few
/// dozen templates.
fn refused_template(name: &str) -> &'static str {
    static NAMES: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let part = name.rsplit(['\\', '/']).next().unwrap_or(name);
    let wanted = format!("template_{}", part.to_ascii_lowercase());
    let mut names = NAMES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&n) = names.iter().find(|n| **n == wanted) {
        return n;
    }
    let n: &'static str = Box::leak(wanted.into_boxed_str());
    names.push(n);
    n
}

/// The image of the bitmap at `bitmap` that the `prt3` at `definition`
/// draws with. Retail binds one: `0x002243c0` takes the system's bitmap from
/// the compiled shader's first parameter bitmap (postprocess `+0x5c`, the
/// `i16` index `0x00224459` reads into the bitmaps block at `+4`, 12-byte
/// entries), and the shader begin binds that entry's image (`+4`, as
/// `0x00016f60` sets the slot frame, `0x0001b0a0` wrapping it by the
/// bitmap's image count at `+0x44`). Nothing in the draw or its callback
/// reads a sprite's own image (`+0`), so sprites of one sheet on several
/// images all sample this one, with the windows they hold.
pub fn sprite_page(m: &dyn GuestMemory, definition: u32, bitmap: u32) -> Result<i16, &'static str> {
    let unread = |_| "tag_unread";
    let block = |at: u32| -> Result<(u32, u32), &'static str> {
        Ok((m.u32(at).map_err(unread)?, m.u32(at.wrapping_add(4)).map_err(unread)?))
    };
    let (count, pp) = block(definition.wrapping_add(postprocess::BLOCK))?;
    if count == 0 {
        return Ok(0);
    }
    let (slots, at) = block(pp.wrapping_add(postprocess::PARAMETER_BITMAPS))?;
    let index = if slots == 0 { -1 } else { m.u16(at).map_err(unread)? as i16 };
    let (entries, table) = block(pp.wrapping_add(postprocess::BITMAPS))?;
    if index < 0 || index as u32 >= entries {
        return Ok(0);
    }
    let image = m.u32(table.wrapping_add(12 * index as u32 + 4)).map_err(unread)? as i32;
    let images = m.u32(bitmap.wrapping_add(0x44)).map_err(|_| "bitmap_unread")?;
    native_render::layer_pass::frame_image(image as f32, images).map(|i| i as i16).ok_or("bitmap_image")
}
