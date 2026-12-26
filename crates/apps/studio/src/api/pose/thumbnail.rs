//! `pose.thumbnail` (docs/apps/studio/agent-api/agent-api-pose.md): the
//! picture the character picker shows on a row, from the same store
//! (`app::pose_thumbs`).

use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use crate::App;
use crate::api::{MethodDef, P, Reply, def, err};
use crate::app::tags_side::Thumb;

pub(super) const THUMBNAIL: MethodDef = def(
    m::POSE_THUMBNAIL,
    "The character picker's picture of one of its rows as a PNG: `map` and `object` as pose.characters lists them. The character stands at its model's rest, three-quarter, 88 pixels square, drawn on a worker and kept on disk. `state` is ready, failed (`why` says so, and the row keeps its glyph) or pending after 20 seconds: ask again",
    r#"{"map":"string","object":"string (0x...)","path?":"string (default under the output directory)"}"#,
    r#"{"state":"ready|failed|pending","png":"string|null","width":"integer","height":"integer","why":"string|null"}"#,
    r#"{"map":"lockout","object":"0xe1a50012"}"#,
);

pub(super) fn thumbnail(app: &mut App, p: &P) -> Reply {
    let map = p.str("map")?.to_owned();
    let text = p.str("object")?.to_owned();
    let object = text
        .strip_prefix("0x")
        .and_then(|hex| u32::from_str_radix(hex, 16).ok())
        .map(map::TagId)
        .ok_or_else(|| err(code::INVALID_PARAMS, format!("object: a tag id as pose.characters lists it (0x...), not {text:?}")))?;
    let out = match p.opt_str("path")? {
        Some(path) => PathBuf::from(path),
        None => studio_proto::output_dir().join("pose").join("thumbs").join(format!("{map}-{:08x}.png", object.0)),
    };
    crate::api::docs::outside_git(&out)?;
    let none = |state: &str, why: Option<&str>| json!({"state": state, "png": Value::Null, "width": 0, "height": 0, "why": why});
    let picture = match app.pose_thumb_wait(&map, object, Duration::from_secs(20)) {
        Thumb::Ready(picture) => std::sync::Arc::clone(picture),
        Thumb::Failed(why) => return Ok(none("failed", Some(why))),
        Thumb::Unasked | Thumb::Pending => return Ok(none("pending", None)),
    };
    if let Some(dir) = out.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| err(code::FAILED, format!("{}: {e}", dir.display())))?;
    }
    crate::headless::write_png(&out, &picture.rgba, picture.width, picture.height)
        .map_err(|e| err(code::FAILED, format!("{}: {e:#}", out.display())))?;
    Ok(json!({"state": "ready", "png": out.display().to_string(), "width": picture.width, "height": picture.height, "why": Value::Null}))
}
