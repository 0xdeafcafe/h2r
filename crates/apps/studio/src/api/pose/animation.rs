//! `pose.animation.save` (docs/apps/studio/agent-api/agent-api-pose.md):
//! the Poses tab's Save as animation card, through the
//! `App::pose_save_animation` it calls.

use serde_json::json;
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::anim::DraftPlacement;
use crate::app::assets::CopyRefusal;
use crate::app::pose_clip::FRAMES;

pub(super) const SAVE: MethodDef = def(
    m::POSE_ANIMATION_SAVE,
    "Save the pose as an animation, as the Poses tab's Save as animation card does: a base clip `name` that holds the posed bones for `frames` frames (30 a second), a new animation of the character's graph in `package` (else the edit target, else Unsorted). It plays as `action` (else the name in lower case, its words joined by _) under `mode`, `class` and `weapon_type`. The mouth is not in it. The same name writes the pose into the same clip again. `doc` is the draft, which anim.* and the Animation window open. Not on the undo stack. REFUSED with nothing posed, for a name another draft or an animation of the graph has, and for a clip edited since the page saved it",
    r#"{"name":"string","action?":"string","mode?":"string (default any)","class?":"string (default any)","weapon_type?":"string (default any)","frames?":"integer (default 30)","package?":"string (defaults to the edit target)"}"#,
    r#"{"doc":"integer","package":"string","tag":"string (tag:jmad:<path>)","map":"string","source":"string (relative to package)","item":"integer","action":"string","frames":"integer","bones":"integer","mouth_left_out":"boolean"}"#,
    r#"{"name":"salute","action":"salute"}"#,
);

pub(super) fn save(app: &mut App, p: &P) -> Reply {
    let name = p.str("name")?.to_owned();
    let mut placement = DraftPlacement::default();
    for (key, field) in [
        ("action", &mut placement.action),
        ("mode", &mut placement.mode),
        ("class", &mut placement.class),
        ("weapon_type", &mut placement.weapon_type),
    ] {
        if let Some(v) = p.opt_str(key)? {
            v.clone_into(field);
        }
    }
    let frames = match p.opt_u64("frames")? {
        Some(n) => usize::try_from(n).unwrap_or(usize::MAX),
        None => FRAMES,
    };
    let package = crate::api::packages::save_target(app, p.opt_str("package")?)?;
    let clip = app.pose_save_animation(&name, frames, &placement, &package).map_err(|e| match e {
        CopyRefusal::Params(why) => err(code::INVALID_PARAMS, why),
        CopyRefusal::Refused(why) => err(code::REFUSED, why),
        CopyRefusal::Failed(why) => err(code::FAILED, why),
    })?;
    Ok(json!({
        "doc": clip.doc,
        "package": clip.saved.package,
        "tag": clip.saved.tag,
        "map": clip.saved.map,
        "source": clip.saved.source,
        "item": clip.saved.item,
        "action": clip.action,
        "frames": clip.frames,
        "bones": clip.bones,
        "mouth_left_out": clip.mouth_left_out,
    }))
}
