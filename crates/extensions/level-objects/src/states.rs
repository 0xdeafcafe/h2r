//! What the object layers share: the opaque pass's entry state, the sorted
//! layer and the refusals.

use super::*;
use gfx::state::{
    CompareFunc, CullMode, DepthBufferMode, FillMode, FrontFace, RenderStateType as R,
};

/// The opaque pass opens with depth writes and clockwise culling. The
/// mounted material supplies each part's overrides when planning the draw.
pub fn opaque_states() -> EntryStates {
    EntryStates::read(|state| {
        Some(match state {
            R::ZEnable => DepthBufferMode::W.xbox_value(),
            R::ZFunc => CompareFunc::LessEqual.xbox_value(),
            R::ZWriteEnable | R::SrcBlend => 1,
            R::ColorWriteEnable => 0x0101_0101,
            R::CullMode => CullMode::Cw.xbox_value(),
            R::FrontFace => FrontFace::Cw.xbox_value(),
            R::FillMode | R::BackFillMode => FillMode::Solid.xbox_value(),
            R::AlphaFunc | R::StencilFunc => CompareFunc::Always.xbox_value(),
            R::StencilFail | R::StencilZFail | R::StencilPass => 0x1e00,
            R::StencilMask | R::StencilWriteMask => 0xff,
            R::BlendOp => 0x8006,
            _ => 0,
        })
    })
}

/// The sorted list's layer: a part with it takes an entry, drawn in slot 9.
pub const SORTED_LAYER: u8 = 15;

/// A refusal of the object stage's own: logged once per message, the
/// item or part skipped (render gaps never panic).
pub fn log_render_gap(what: String) {
    static LOGGED: std::sync::Mutex<Option<HashSet<String>>> = std::sync::Mutex::new(None);
    let mut logged = LOGGED.lock().unwrap_or_else(|e| e.into_inner());
    if logged.get_or_insert_with(HashSet::new).insert(what.clone()) {
        eprintln!("native-objects: not drawn (render gap): {what}");
    }
}

/// Notes an armed object's draws in `set` as dropped before the encode
/// (`render.object`'s `gpu` stage, [`native_render::object_tap`]).
pub fn tap_held<'a>(set: impl IntoIterator<Item = &'a (u32, PlannedDraw)>, view: u8, why: &str) {
    let Some(armed) = native_render::object_tap::armed() else { return };
    let label = format!("objects:view{view}:held");
    for (_, d) in set.into_iter().filter(|(_, d)| d.instance.0 == armed) {
        let mut tap = d.tapped(&label, (0, 0), None);
        tap.reason = Some(why.to_owned());
        native_render::object_tap::note(tap);
    }
}
