//! `ui.hide`, `ui.duplicate`, `ui.set_string` and `ui.set_skin`: a retail screen's tag
//! edits past a rect, as the agent API ([`super::Provider`], registered
//! in [`super::seams`]). Each is a write of the screen's `wgit` tag in
//! the open menu map's tag document (`app::ui_screens::edit::retail_tag`,
//! docs/extensions/game/ui-builder.md "Retail tag edits"): an undo step of the
//! window's, saved with the map as a patch by `ui.save`. They answer as
//! the other edits do ([`super::ui_edit`]); a screen of ours is refused.

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::scenario::refused;
use super::ui_edit::{EDITED, def, edit, edited, need_pick};
use super::{MethodDef, P, Provider, Reply};
use crate::App;
use crate::app::Action;
use crate::app::ui_screens::edit::EditAction;

/// The retail tag edit provider.
#[derive(Default)]
pub struct UiRetail;

const METHODS: &[MethodDef] = &[
    def(
        m::UI_HIDE,
        "Hide a retail text or bitmap: park its block off screen, where the disc keeps its spare blocks, one undo step (a button, a list, a table and the title are refused with their owner; ui.revert shows it again)",
        r#"{"id":"string"}"#,
        r#"{"hidden":"string","widget":"null","findings":"[{text,ids}]","sink":"retail","dirty":"boolean"}"#,
        r#"{"id":"text.10"}"#,
    ),
    def(
        m::UI_DUPLICATE,
        "Copy a retail text, button or bitmap: append a copy of its block element to the end of its block (no other block changes its index), optionally at a rect, one undo step; the copy is selected. A bitmap has the size of its image, and a rect of another size is refused before anything is copied. A full block grows only with Edit > Allow growing full blocks, which grow: true turns on",
        r#"{"id":"string","rect?":"[top,left,bottom,right]","grow?":"boolean"}"#,
        r#"{"copy":"string","of":"string","widget":"{id,rect,pixels,kind,...}","findings":"[{text,ids}]","sink":"retail","dirty":"boolean"}"#,
        r#"{"id":"text.10","rect":[95,-260,75,70],"grow":true}"#,
    ),
    def(
        m::UI_SET_STRING,
        "Set the string ID of a retail title, text or button to a string by name (lowercase letters, digits and _; added to the map when it has none), one undo step. shows is the stand-in text the picture draws for that string, which the game's code answers at run time (the tool's, not saved)",
        r#"{"id":"string","string":"string","shows?":"string"}"#,
        EDITED,
        r#"{"id":"text.10","string":"lobby_mode","shows":"CUSTOM GAMES"}"#,
    ),
    def(
        m::UI_SET_SKIN,
        "Set the list skin of the retail screen shown, an index into the shared UI globals' skins (0 is the default; a package's `skin` item adds more), in every pane that has a list, one undo step. The skin sets where the list's scroll arrows sit; ui.export_edits writes it as a set_list_skin edit",
        r#"{"skin":"integer (0..255)"}"#,
        EDITED,
        r#"{"skin":22}"#,
    ),
    def(
        m::UI_SET_IMAGE,
        "Set which image of its bitmap a retail bitmap block draws (its image index), one undo step; an image past the disc's (one a package's `bitmap-images` item appends) draws only once ui.apply_edits' art names a PNG for it. ui.export_edits writes it as a set_image edit",
        r#"{"id":"string","image":"integer (0 or more)"}"#,
        r#"{"image":"integer","widget":"{id,rect,pixels,kind,...}","findings":"[{text,ids}]","sink":"retail","dirty":"boolean"}"#,
        r#"{"id":"bitmap.1","image":3}"#,
    ),
    def(
        m::UI_APPLY_EDITS,
        "Show the retail screen picked with a retail edit file's edits made on it, as the package build makes them, so ui.render draws a package's design: every edit of the file is put back to the loaded map first, then made in order (set_rect, hide, duplicate, set_string, set_image, set_list_skin, set_list_y) as undo steps in the open mainmenu map's tag document. The file must edit the screen shown and pane 0 (the pane the picture draws). set_string draws the file's `shows` text for its name. set_list_y moves the first list vertically in the preview. set_list_rows sets how many rows the picture shows of the list (the rows our hooks add to the Xbox Live hub, at the game's pitch for that count); a bitmap's set_rect gives its top and left, as the package build takes it. art maps an image index the file's set_image edits name to a PNG path drawn for that image (the package's appended art, which the disc's bitmap lacks)",
        r#"{"file":"string (a retail edit file)","art?":"{\"<image index>\":\"<png path>\"}"}"#,
        r#"{"file":"string","screen":"string","applied":"[string]","skipped":"[string]","art":"[integer]","dirty":"boolean"}"#,
        r#"{"file":"content/ui/retail-edits/pregame_lobby.yaml"}"#,
    ),
];

impl Provider for UiRetail {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !METHODS.iter().any(|d| d.name == method) {
            return None;
        }
        Some(call(app, method, &P(params)))
    }
}

fn call(app: &mut App, method: &str, p: &P) -> Reply {
    need_pick(app)?;
    if method == m::UI_APPLY_EDITS {
        return apply_edits(app, p);
    }
    if method == m::UI_SET_SKIN {
        let skin = p.u64("skin")?;
        let skin = i16::try_from(skin)
            .ok()
            .filter(|s| *s <= boot::ui_kit::retail_edits::MAX_SKIN)
            .ok_or_else(|| {
                super::err(
                    code::INVALID_PARAMS,
                    format!("skin: {skin} is not 0 to {}", boot::ui_kit::retail_edits::MAX_SKIN),
                )
            })?;
        edit(app, EditAction::SetListSkin { skin })?;
        let mut reply = edited(app, "list.0")?;
        reply["skin"] = json!(skin);
        return Ok(reply);
    }
    let id = p.str("id")?.to_owned();
    match method {
        m::UI_HIDE => {
            edit(app, EditAction::Hide { id: id.clone() })?;
            let mut reply = edited(app, &id)?;
            reply["hidden"] = json!(id);
            Ok(reply)
        }
        m::UI_DUPLICATE => {
            let rect = match p.get("rect") {
                Some(_) => Some(super::ui_edit::rect(p, "rect")?),
                None => None,
            };
            if let Some(rect) = rect {
                copy_keeps_size(app, &id, rect)?;
            }
            if p.get("grow").and_then(Value::as_bool) == Some(true) {
                app.perform(Action::SetAllowGrowth(true), false)
                    .map_err(refused)?;
            }
            let mark = app.tags.undo_len();
            edit(app, EditAction::Duplicate { id: id.clone() })?;
            let copy = app.ui_screens.edit.selected.clone().ok_or_else(|| {
                super::err(code::FAILED, format!("{id} was copied, and no copy is selected"))
            })?;
            if let Some(rect) = rect {
                edit(
                    app,
                    EditAction::SetRect {
                        id: copy.clone(),
                        rect,
                        merge: false,
                    },
                )?;
                // The copy and its place are one step.
                if app.tags.undo_len() > mark + 1 {
                    app.tags.squash(mark, format!("copied {id} to {copy}"));
                }
            }
            let mut reply = edited(app, &copy)?;
            reply["copy"] = json!(copy);
            reply["of"] = json!(id);
            Ok(reply)
        }
        m::UI_SET_IMAGE => {
            let image = p.u64("image")?;
            let image = i16::try_from(image).map_err(|_| {
                super::err(code::INVALID_PARAMS, format!("image: {image} is not an image index"))
            })?;
            edit(
                app,
                EditAction::SetImage {
                    id: id.clone(),
                    image,
                },
            )?;
            let mut reply = edited(app, &id)?;
            reply["image"] = json!(image);
            Ok(reply)
        }
        m::UI_SET_STRING => {
            let string = p.str("string")?.to_owned();
            let shows = p.opt_str("shows")?.map(str::to_owned);
            edit(
                app,
                EditAction::SetString {
                    id: id.clone(),
                    string: string.clone(),
                    shows,
                },
            )?;
            let mut reply = edited(app, &id)?;
            reply["string"] = json!(string);
            Ok(reply)
        }
        _ => Err(super::err(
            code::METHOD_NOT_FOUND,
            format!("no method {method}"),
        )),
    }
}

/// Whether a copy of `id` can be put at `rect`. A widget that is not there is
/// the copy's own refusal.
fn copy_keeps_size(app: &mut App, id: &str, rect: [i16; 4]) -> Result<(), RpcError> {
    use crate::app::ui_screens::edit::retail::keeps_size;
    use crate::app::ui_screens::edit::retail_tag::retail_only;

    let retail = app.ui_screens.pick.as_ref().is_some_and(|pick| retail_only(pick, "copying a widget").is_ok());
    if !retail {
        return Ok(());
    }
    let Ok(widget) = app.ui_screens.edit_widget(id) else { return Ok(()) };
    keeps_size(&widget, rect).map_err(|e| super::err(code::REFUSED, e))
}

/// `rect` for block `block`, as the editor takes it: a bitmap's file rect
/// gives its top and left only (its size is its image's), so the widget's
/// own size is kept, as the package build keeps it.
fn sized(
    app: &mut App,
    block: &boot::ui_kit::retail_edits::BlockName,
    rect: [i16; 4],
) -> Result<[i16; 4], RpcError> {
    use boot::ui_kit::retail_edits::{BlockKind, BlockName};
    if !matches!(block, BlockName::Block(BlockKind::Bitmap, _)) {
        return Ok(rect);
    }
    let w = app
        .ui_screens
        .edit_widget(&block.to_string())
        .map_err(|e| super::err(code::FAILED, e))?;
    Ok(keep_size(rect, w.rect))
}

/// `rect`'s top and left, with the size of `own`.
fn keep_size(rect: [i16; 4], own: [i16; 4]) -> [i16; 4] {
    let [t, l, b, r] = own;
    [rect[0], rect[1], rect[0] - (t - b), rect[1] + (r - l)]
}

/// `ui.apply_edits`: a retail edit file's edits made on the retail screen
/// shown, so `ui.render` draws what the package build would make of it.
fn apply_edits(app: &mut App, p: &P) -> Reply {
    use boot::ui_kit::retail_edits::{self, Edit};

    use crate::app::ui_screens::edit::retail::PANE;
    use crate::app::ui_screens::edit::retail_tag::retail_only;

    let pick = app.ui_screens.pick.clone().ok_or_else(|| {
        super::err(code::NO_DOCUMENT, "no screen is shown: ui.pick {\"retail\": ...}")
    })?;
    let tag = retail_only(&pick, "applying a retail edit file")
        .map_err(|e| super::err(code::REFUSED, e))?
        .to_owned();
    let path = p.str("file")?;
    let text = std::fs::read_to_string(path)
        .map_err(|e| super::err(code::INVALID_PARAMS, format!("{path}: {e}")))?;
    let name = std::path::Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("edits");
    let file =
        retail_edits::parse(name, &text).map_err(|e| super::err(code::INVALID_PARAMS, e))?;
    if !file.screen.eq_ignore_ascii_case(&tag) {
        return Err(super::err(
            code::INVALID_PARAMS,
            format!("{path} edits {}, and the screen shown is {tag}", file.screen),
        ));
    }
    if file.pane != PANE {
        return Err(super::err(
            code::INVALID_PARAMS,
            format!("{path} edits pane {}; the picture draws pane {PANE}", file.pane),
        ));
    }
    app.perform(Action::SetAllowGrowth(true), false)
        .map_err(refused)?;
    // From the loaded map, so each call shows the file alone.
    edit(app, EditAction::Revert(None))?;
    let mut applied = Vec::new();
    let skipped: Vec<String> = Vec::new();
    for e in &file.edits {
        let lines = match e {
            Edit::SetRect { block, rect } => {
                let rect = sized(app, block, *rect)?;
                edit(
                    app,
                    EditAction::SetRect {
                        id: block.to_string(),
                        rect,
                        merge: false,
                    },
                )?
            }
            Edit::Hide { block } => edit(
                app,
                EditAction::Hide {
                    id: block.to_string(),
                },
            )?,
            Edit::Duplicate { block, rect, copy } => {
                let mut lines = edit(
                    app,
                    EditAction::Duplicate {
                        id: block.to_string(),
                    },
                )?;
                let made = app.ui_screens.edit.selected.clone();
                if made.as_deref() != Some(copy.to_string().as_str()) {
                    return Err(super::err(
                        code::FAILED,
                        format!("{block} was copied to {made:?}, and the file says {copy}"),
                    ));
                }
                let rect = sized(app, copy, *rect)?;
                lines.extend(edit(
                    app,
                    EditAction::SetRect {
                        id: copy.to_string(),
                        rect,
                        merge: false,
                    },
                )?);
                lines
            }
            Edit::SetString { block, name } => edit(
                app,
                EditAction::SetString {
                    id: block.to_string(),
                    string: name.clone(),
                    shows: file.shows.get(name).cloned(),
                },
            )?,
            Edit::SetImage { block, image } => edit(
                app,
                EditAction::SetImage {
                    id: block.to_string(),
                    image: *image,
                },
            )?,
            Edit::SetListSkin { skin, .. } => edit(app, EditAction::SetListSkin { skin: *skin })?,
            Edit::SetListY { y, .. } => {
                // Studio draws pane zero. Its list handle starts at the tag's anchor.
                let id = "list.0".to_owned();
                let w = app.ui_screens.edit_widget(&id).map_err(|e| super::err(code::FAILED, e))?;
                let dy = y.checked_sub(w.rect[0]).ok_or_else(|| {
                    super::err(code::INVALID_PARAMS, "list move exceeds the UI coordinate range")
                })?;
                edit(app, EditAction::Move { id, dx: 0, dy, merge: false })?
            }
            Edit::SetListRows { rows, .. } => {
                edit(app, EditAction::SetListRows { rows: *rows })?
            }
        };
        applied.extend(lines);
    }
    let mut drawn = Vec::new();
    if let Some(art) = p.get("art") {
        let art = art.as_object().ok_or_else(|| {
            super::err(code::INVALID_PARAMS, "art: an object of image index to PNG path")
        })?;
        for (index, png) in art {
            let bad =
                |what: String| super::err(code::INVALID_PARAMS, format!("art {index}: {what}"));
            let image: i16 = index.parse().map_err(|_| bad("not an image index".into()))?;
            let png = png.as_str().ok_or_else(|| bad("not a PNG path".into()))?;
            let widget = file
                .edits
                .iter()
                .find_map(|e| match e {
                    Edit::SetImage { block, image: i } if *i == image => Some(block.to_string()),
                    _ => None,
                })
                .ok_or_else(|| bad("the file sets no bitmap to that image".into()))?;
            let (bitmap, _) = app.ui_screens.widget_bitmap(&widget).ok_or_else(|| {
                super::err(
                    code::FAILED,
                    format!("{widget}: no bitmap of the disc is drawn"),
                )
            })?;
            let bytes = std::fs::read(png).map_err(|e| bad(format!("{png}: {e}")))?;
            let rgba = bitmap_edit::decode_png(&bytes).map_err(|e| bad(format!("{png}: {e}")))?;
            if !app
                .ui_screens
                .show_image(&bitmap, image as usize, Some(rgba))
            {
                return Err(super::err(
                    code::FAILED,
                    format!("{bitmap}: the disc has no such bitmap"),
                ));
            }
            drawn.push(image);
        }
    }
    Ok(json!({
        "file": path,
        "screen": tag,
        "applied": applied,
        "skipped": skipped,
        "art": drawn,
        "dirty": app.session.is_dirty(),
    }))
}

#[cfg(test)]
mod tests {
    use super::keep_size;

    /// A bitmap's file rect is a point: the widget keeps its image's size.
    #[test]
    fn a_bitmaps_file_rect_gives_its_top_left_only() {
        assert_eq!(keep_size([108, 52, 108, 52], [100, -40, 20, 120]), [108, 52, 28, 212]);
        assert_eq!(keep_size([0, 0, 0, 0], [10, 10, 0, 30]), [0, 0, -10, 20]);
    }
}
