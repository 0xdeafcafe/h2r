//! `image.*`: image generation over the agent API ([`super::Provider`],
//! registered in [`super::seams`]; docs/apps/studio/agent-api/agent-api.md, "Generating
//! images").
//!
//! `image.generate` checks its params, reads the slot and the references
//! from the open map, starts the job and answers with its id at once
//! (with `review`, the job is queued as a Review item, `app::review`);
//! `image.result` reads the job. `image.apply`, `image.accept` and
//! `image.discard` run the commands the window's `Action::Image` runs,
//! which write through the Textures tool's `BitmapAction`s
//! (`app::image_gen`).

use std::path::PathBuf;

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::image_gen::{EditMask, GenInput, RefInput};
use crate::imagegen::Alpha;

/// The `image.*` provider. Its jobs live on the app
/// (`App::imagegen`), shared with the window.
#[derive(Default)]
pub struct ImageGenApi;

const RESULT_SHAPE: &str = r#"{"id":"integer","state":"running|done|failed","why?":"string","error?":"missing|unauthenticated|quota|no_image|failed","generator":"string","elapsed_ms":"integer","prompt":"string","references":"[{path,origin,bitmap?,image?}]","slot":"{bitmap,name,image,width,height,format,bumps}|null","size":"[w,h]|null","dir":"string","from":"integer|null","raw?":"{path,width,height}","fitted?":"{path,width,height,format,alpha}","revised_prompt?":"string|null","out?":"string|null","applied":"boolean","accepted":"[path]|null","discarded":"boolean"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::IMAGE_GENERATE,
        "Generate a picture from a prompt and reference pictures (PNG paths, or {bitmap, image} of the open map, exported for the generator), for image `image` of `bitmap` (fitted to the size it is painted at, its format and alpha; for one of bumps the picture is asked for as heights and made into directions) or a `size`. `image: \"new\"` first adds an image to `bitmap` (bitmap.image.add, shaped like image `like`, default 0, or at `size`) and generates into it; `slot` names it. The references are the user's picks. Runs as a job: answers with its id at once; image.result has the outcome. `review` queues the picture as a Review item for the owner (review.add with this job) and answers the item's id: the picture stays out of its slot until the owner accepts it, so no image.apply or image.accept follows. With `from` the candidate of an open item, that item takes the new picture and is pending again. `brief` is the sha256 of a reference.brief (docs/apps/studio/visual-bible.md): its text opens the prompt, the provenance records its digest and index revision, and a reference of the open map's bitmaps or under <data>/reference (a retail picture) is refused with ai.disc_upload",
        r#"{"prompt":"string","references":"[path | {bitmap, image?}]","bitmap?":"string","image?":"integer|\"new\"","like?":"integer","size?":"[w,h]","alpha?":"auto|image|luma|key|opaque","out?":"string","from?":"integer","review?":"{title, note?}","brief?":"string (a reference.brief sha256)"}"#,
        r#"{"id":"integer","state":"running","generator":"string","slot":"{bitmap,image}|null","review?":"integer"}"#,
        r#"{"prompt":"a round blue badge","references":[],"bitmap":"floor"}"#,
    ),
    def(
        m::IMAGE_EDIT,
        "Edit the masked pixels of a bitmap image. Give a slot-sized PNG (transparent pixels are editable) or rectangles in slot pixels. Read the fitted preview with image.result and write it with image.accept",
        r#"{"bitmap":"string","image?":"integer","mask":"PNG path | [{x,y,w,h}]","prompt":"string","references?":"[path | {bitmap,image?}]"}"#,
        r#"{"id":"integer","state":"running"}"#,
        r#"{"bitmap":"floor","mask":[{"x":1,"y":1,"w":2,"h":2}],"prompt":"paint these tiles blue"}"#,
    ),
    def(
        m::IMAGE_VARIATIONS,
        "Make 1 to 8 alternate pictures from the same bitmap image. Each id identifies an independent preview for image.result and image.accept",
        r#"{"bitmap":"string","image?":"integer","n?":"integer"}"#,
        r#"{"ids":"[integer]","state":"running"}"#,
        r#"{"bitmap":"floor","n":2}"#,
    ),
    def(
        m::IMAGE_RESULT,
        "An image.generate job (the newest without `id`): its state, why it failed, the generator's picture, the picture fitted to the slot, whether it is applied, accepted or discarded",
        r#"{"id?":"integer"}"#,
        RESULT_SHAPE,
        r#"{"id":1}"#,
    ),
    def(
        m::IMAGE_APPLY,
        "Write a finished job's fitted picture into its slot as one Textures undo step, so the canvas, the UI Screens pictures, ui.render and the paired game show it in place",
        r#"{"id":"integer"}"#,
        r#"{"id":"integer","applied":"boolean","line":"string"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::IMAGE_ACCEPT,
        "Keep a job's picture in its slot (applying it first): it saves with the map like any texture edit. Writes provenance.json (prompt, references, generator, slot) in the job's directory, logs it, and with `save` copies the art and its provenance into that directory. A job made to a size keeps only the art and its provenance",
        r#"{"id":"integer","save?":"string"}"#,
        r#"{"id":"integer","accepted":"boolean","files":"[path]"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::IMAGE_DISCARD,
        "Take a job's picture out of its slot: its undo step while it is the bitmap's newest, else the slot's original pixels imported back",
        r#"{"id":"integer"}"#,
        r#"{"id":"integer","discarded":"boolean","line":"string"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::IMAGE_STOP,
        "Stop a job that is still generating: it ends as failed with error kind `stopped`, and its picture, should one come, is not taken. `stopped` is false for one that had ended",
        r#"{"id":"integer"}"#,
        r#"{"id":"integer","stopped":"boolean"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::IMAGE_REFIT,
        "Fit a finished job's kept generated.png into its slot again with another `alpha` (auto, image, luma, key or opaque): rewrites fitted.png, and a job in its slot (one more undo step) or queued for review shows the new fit. Refused for a running or discarded job",
        r#"{"id":"integer","alpha":"auto|image|luma|key|opaque"}"#,
        r#"{"id":"integer","alpha":"image|luma|key|opaque","line":"string"}"#,
        r#"{"id":1,"alpha":"key"}"#,
    ),
];

impl Provider for ImageGenApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::IMAGE_GENERATE => generate(app, &p),
            m::IMAGE_EDIT => edit(app, &p),
            m::IMAGE_VARIATIONS => variations(app, &p),
            m::IMAGE_RESULT => result(app, &p),
            m::IMAGE_APPLY => {
                let id = id(&p);
                id.and_then(|id| {
                    app.image_apply(id)
                        .map(|line| json!({"id": id, "applied": true, "line": line}))
                        .map_err(refused)
                })
            }
            m::IMAGE_ACCEPT => id(&p).and_then(|id| {
                let save = p.opt_str("save")?.map(PathBuf::from);
                app.image_accept(id, save.as_deref())
                    .map(|files| {
                        json!({
                            "id": id,
                            "accepted": true,
                            "files": files.iter().map(|f| f.display().to_string()).collect::<Vec<_>>(),
                        })
                    })
                    .map_err(refused)
            }),
            m::IMAGE_DISCARD => id(&p).and_then(|id| {
                app.image_discard(id)
                    .map(|line| json!({"id": id, "discarded": true, "line": line}))
                    .map_err(refused)
            }),
            m::IMAGE_STOP => id(&p).and_then(|id| {
                if app.image_jobs().job(id).is_none() {
                    return Err(bad(format!("no image {id} (image.result lists the last ones)")));
                }
                Ok(json!({"id": id, "stopped": app.imagegen.stop(id)}))
            }),
            m::IMAGE_REFIT => id(&p).and_then(|id| {
                let alpha = Alpha::parse(p.str("alpha")?)
                    .ok_or_else(|| bad("alpha is auto, image, luma, key or opaque"))?;
                let line = app.image_refit(id, alpha).map_err(refused)?;
                let used = app
                    .image_jobs()
                    .job(id)
                    .and_then(|j| j.outcome())
                    .map_or("image", |o| o.alpha.name());
                Ok(json!({"id": id, "alpha": used, "line": line}))
            }),
            _ => return None,
        })
    }
}

fn bad(e: impl Into<String>) -> RpcError {
    err(code::INVALID_PARAMS, e)
}

/// An app-side refusal: a missing map or bitmap is NO_DOCUMENT, an
/// unknown job or a bad name INVALID_PARAMS, the rest REFUSED.
fn refused(e: String) -> RpcError {
    if e.starts_with("no map") || e.starts_with("no scenario") {
        err(code::NO_DOCUMENT, e)
    } else if e.starts_with("no image") || e.contains("not a bitmap") || e.contains("no bitmap") {
        bad(e)
    } else if e.contains("os error") {
        err(code::FAILED, e)
    } else {
        err(code::REFUSED, e)
    }
}

fn id(p: &P) -> Result<u64, RpcError> {
    p.opt_u64("id")?.ok_or_else(|| bad("id is required"))
}

fn reference(v: &Value) -> Result<RefInput, RpcError> {
    if let Some(s) = v.as_str() {
        return Ok(RefInput::File(PathBuf::from(s)));
    }
    let bitmap = v["bitmap"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| bad("a reference is a PNG path or {bitmap, image?}"))?;
    let image = match &v["image"] {
        Value::Null => 0,
        x => x
            .as_u64()
            .ok_or_else(|| bad("a reference's image is a whole number"))? as usize,
    };
    Ok(RefInput::Map {
        bitmap: bitmap.to_owned(),
        image,
    })
}

fn edit_input(p: &P, prompt: &str) -> Result<GenInput, RpcError> {
    let bitmap = p.str("bitmap")?;
    if bitmap.trim().is_empty() || prompt.trim().is_empty() {
        return Err(bad("bitmap and prompt must contain text"));
    }
    Ok(GenInput {
        prompt: prompt.to_owned(),
        references: Vec::new(),
        slot: Some((bitmap.to_owned(), p.opt_usize("image")?.unwrap_or(0))),
        size: None,
        alpha: Alpha::Auto,
        out: None,
        from: None,
    })
}

fn mask_param(p: &P) -> Result<EditMask, RpcError> {
    let mask = p.get("mask").ok_or_else(|| bad("mask is required"))?;
    if let Some(path) = mask.as_str() {
        if path.is_empty() {
            return Err(bad("mask PNG path is empty"));
        }
        return Ok(EditMask::Png(PathBuf::from(path)));
    }
    let rects = mask.as_array().filter(|r| !r.is_empty())
        .ok_or_else(|| bad("mask is a PNG path or a non-empty list of {x,y,w,h} rectangles"))?;
    let mut result = Vec::with_capacity(rects.len());
    for rect in rects {
        let rect = P(rect);
        let component = |k| u32::try_from(rect.u64(k)?).map_err(|_| bad(format!("mask {k} is too large")));
        let xywh = [component("x")?, component("y")?, component("w")?, component("h")?];
        if xywh[2] == 0 || xywh[3] == 0 {
            return Err(bad("mask rectangle width and height must be positive"));
        }
        result.push(xywh);
    }
    Ok(EditMask::Rects(result))
}

fn edit(app: &mut App, p: &P) -> Reply {
    let mut input = edit_input(p, p.str("prompt")?)?;
    let mask = mask_param(p)?;
    if let Some(refs) = p.get("references") {
        let refs = refs.as_array().ok_or_else(|| bad("references is a list"))?;
        if refs.len() > 10 {
            return Err(bad("at most 10 references"));
        }
        input.references = refs.iter().map(reference).collect::<Result<_, _>>()?;
    }
    let id = app.image_edit(input, mask).map_err(refused)?;
    Ok(json!({"id": id, "state": "running"}))
}

fn variations(app: &mut App, p: &P) -> Reply {
    let input = edit_input(p, "Make a variation of this image, preserving its subject, palette and framing.")?;
    let n = p.opt_usize("n")?.unwrap_or(1);
    if !(1..=8).contains(&n) {
        return Err(bad("n must be between 1 and 8"));
    }
    let ids = app.image_variations(input, n).map_err(refused)?;
    Ok(json!({"ids": ids, "state": "running"}))
}

fn generate(app: &mut App, p: &P) -> Reply {
    let prompt = p.str("prompt")?.to_owned();
    if prompt.trim().is_empty() {
        return Err(bad("prompt is empty"));
    }
    let references = p
        .get("references")
        .and_then(Value::as_array)
        .ok_or_else(|| bad("references is a list (empty for none)"))?
        .iter()
        .map(reference)
        .collect::<Result<Vec<_>, _>>()?;
    if references.len() > 10 {
        return Err(bad("at most 10 references"));
    }
    // A brief takes pictures of ours only (docs/apps/studio/visual-bible.md,
    // "For AI asset tools"): never a bitmap of the disc's map, never a
    // capture under <data>/reference. Its text opens the prompt.
    let brief = match p.opt_str("brief")? {
        None => None,
        Some(sha) => Some(super::reference::find_brief(app, sha)?),
    };
    if brief.is_some()
        && let Some(why) = references.iter().find_map(|r| match r {
            RefInput::Map { bitmap, image } => Some(format!("reference {bitmap} image {image} is a picture of the disc")),
            RefInput::File(path) if super::reference::is_reference_data(app, path) => {
                Some(format!("reference {} is a retail capture", path.display()))
            }
            RefInput::File(_) => None,
        })
    {
        let mut e = err(
            code::REFUSED,
            format!("ai.disc_upload: {why}: a job with a reference brief takes pictures of ours only"),
        );
        e.data = Some(json!({"error": "ai.disc_upload"}));
        return Err(e);
    }
    let prompt = match &brief {
        Some(b) if !b.text.is_empty() => format!("{}

{prompt}", b.text),
        _ => prompt,
    };
    // `image: "new"` adds an image to the bitmap first (shaped like image
    // `like`, or at `size`) and generates into it.
    let new = p.get("image").and_then(Value::as_str) == Some("new");
    let image = if new {
        None
    } else {
        match p.get("image") {
            Some(Value::String(s)) => {
                return Err(bad(format!("image is a whole number or \"new\", not {s:?}")));
            }
            _ => p.opt_u64("image")?.map(|n| n as usize),
        }
    };
    let like = p.opt_usize("like")?;
    if like.is_some() && !new {
        return Err(bad("like goes with image \"new\""));
    }
    let mut slot = match p.opt_str("bitmap")? {
        Some(b) => Some((b.to_owned(), image.unwrap_or(0))),
        None if image.is_some() || new => return Err(bad("image needs bitmap")),
        None => None,
    };
    let mut size = match p.get("size") {
        None | Some(Value::Null) => None,
        Some(v) => match v.as_array().map(Vec::as_slice) {
            Some([w, h]) => match (w.as_u64(), h.as_u64()) {
                (Some(w), Some(h)) if (1..=4096).contains(&w) && (1..=4096).contains(&h) => {
                    Some((w as u32, h as u32))
                }
                _ => return Err(bad("size is [w, h], each 1 to 4096")),
            },
            _ => return Err(bad("size is [w, h]")),
        },
    };
    if slot.is_some() && size.is_some() && !new {
        return Err(bad("give bitmap or size, not both: a slot has its own size"));
    }
    let alpha = match p.opt_str("alpha")? {
        None => Alpha::Auto,
        Some(s) => Alpha::parse(s).ok_or_else(|| bad("alpha is auto, image, luma, key or opaque"))?,
    };
    let out = p.opt_str("out")?.map(PathBuf::from);
    let from = p.opt_u64("from")?;
    // `review` leaves the picture for the owner's verdict (app::review).
    let review = match p.get("review") {
        None => None,
        Some(r) => {
            let title = r["title"]
                .as_str()
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| bad("review is {title, note?}: the title the Review panel lists"))?;
            let note = match &r["note"] {
                Value::Null => "",
                n => n
                    .as_str()
                    .ok_or_else(|| bad("review: note is a string"))?,
            };
            Some((title.to_owned(), note.to_owned()))
        }
    };
    if let Some(f) = from
        && app.image_jobs().job(f).is_none()
    {
        return Err(bad(format!("no image {f} to regenerate (image.result lists the last ones)")));
    }
    if new {
        if app.image_jobs().busy() {
            return Err(err(
                code::REFUSED,
                "an image is still being generated: wait for it (image.result)",
            ));
        }
        let (bitmap, _) = slot.take().expect("new needs bitmap, checked above");
        let index = app
            .image_new_slot(&bitmap, like.unwrap_or(0), size.take())
            .map_err(refused)?;
        slot = Some((bitmap, index));
    }
    let input = GenInput {
        prompt,
        references,
        slot,
        size,
        alpha,
        out,
        from,
    };
    let slot = input
        .slot
        .as_ref()
        .map(|(bitmap, image)| json!({"bitmap": bitmap, "image": image}));
    let id = match brief {
        Some(b) => app.image_generate_briefed(input, b.stamp()),
        None => app.image_generate(input),
    }
    .map_err(refused)?;
    let mut reply = json!({
        "id": id,
        "state": "running",
        "generator": app.imagegen.source_name(),
        "slot": slot,
    });
    if let Some((title, note)) = review {
        let item = app
            .review_queue_image(id, &title, &note, from)
            .map_err(refused)?;
        reply["review"] = json!(item);
    }
    Ok(reply)
}

fn result(app: &mut App, p: &P) -> Reply {
    let jobs = app.image_jobs();
    let job = match p.opt_u64("id")? {
        Some(id) => jobs
            .job(id)
            .ok_or_else(|| bad(format!("no image {id} (the last {} are kept)", crate::imagegen::KEEP)))?,
        None => jobs
            .last()
            .ok_or_else(|| err(code::REFUSED, "no image has been generated: image.generate starts one"))?,
    };
    Ok(job.report())
}
