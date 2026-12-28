//! `make.*`: pictures from references, "make one like this" and "make with code"
//! (docs/apps/studio/asset-makers.md, docs/apps/studio/agent-api/agent-api-media.md,
//! "Asset makers"). Keep belongs to the owner (`scope::OWNER_ONLY`).

use std::path::PathBuf;

use serde_json::{Map, Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::asset_maker::LikeRequest;
use crate::asset_maker::references::{Draft, Role, Target};

/// The `make.*` provider.
pub struct AssetMaker;

const PICTURE_DRAFT: &str = r#"{"target":"bitmap|material|null","update":"bool","notes":"string","tag":"string","package":"string","map_only":"bool","rect":"[x,y,w,h]|null","size":"[w,h]|null","view":"model|flat","before":"bool","part":"integer|null","run":"integer|null","references":"[{index,name,role,thumbnail,protected,send_pixels,picked}]"}"#;
const PICTURE_RESULT: &str = r#"{"id":"integer","state":"running|done|failed|stopped","alternatives":"[{path}]","picked":"integer|null","outputs":"[{role,path?,state}]","preview":"path|null","error":"string|null","why":"string|null","kept":"object|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        m::MAKE_STAGE,
        "Open Make with a local picture to preview. Check its destination without writing a package or requesting generation",
        r#"{"file":"path","kind?":"texture|icon|decal|sprite","name?":"string","package?":"string"}"#,
        r#"{"file":"string","size":"[w,h]","alpha":"bool","package":"string","tag":"string|null","why":"string|null"}"#,
        r#"{"file":"$OUT/badge.png","kind":"icon","package":"mine"}"#,
    ),
    def(
        m::MAKE_KINDS,
        "The capability table: model, shader, effect, material, bitmap and sound (bitmap first), each by its Classic maker (by hand or from a file) and its AI maker (a generator from words). Each cell names its maker, the methods it runs, what it takes in, its prerequisites with whether each is met now, its `state` (ready, needs, or none where ick has no such maker, with why) and, for an AI maker, the image source (`codex` by default). Asks Codex for its sign-in when the last answer is a minute old. Nothing is generated or written",
        r#"{"kind?":"bitmap|sound|model|shader|material|effect"}"#,
        r#"{"kinds":"[{kind, label, classic: cell, ai: cell}]","source":"string"}"#,
        r#"{"kind":"bitmap"}"#,
    ),
    def(
        m::MAKE_PICTURE_OPEN,
        "Open Picture AI with an empty draft or a starting picture or material. With update, prepare to replace that target in place. This call cannot authorise sending a disc picture",
        r#"{"target?":"{kind:bitmap,bitmap,image?,package?}|{kind:material,material}","update?":"bool","rect?":"[x,y,w,h]"}"#,
        PICTURE_DRAFT,
        r#"{"target":{"kind":"bitmap","bitmap":"floor"}}"#,
    ),
    def(
        m::MAKE_PICTURE_DRAFT,
        "Read or change Picture AI's words, size, destination, preview and part. A target fixes size. An empty package uses the edit target. A part limits the change to that part of the model. Pass null for the whole picture",
        r#"{"notes?":"string","size?":"[w,h]|null (clear with null)","tag?":"string","package?":"string","map_only?":"bool","view?":"model|flat","before?":"bool (show the original)","part?":"integer (zero-based)|null"}"#,
        PICTURE_DRAFT,
        r#"{"notes":"A round blue badge","package":"mine","tag":"ui\\icons\\badge"}"#,
    ),
    def(
        m::MAKE_PICTURE_REFERENCE_ADD,
        "Add one reference by tag or local file. Role says what to draw from it. Files whose origin requires a person are marked in the draft",
        r#"{"target?":"{kind:bitmap,bitmap,image?,package?}|{kind:material,material}","file?":"path","role?":"style|shape|colours"}"#,
        PICTURE_DRAFT,
        r#"{"target":{"kind":"bitmap","bitmap":"floor"},"role":"shape"}"#,
    ),
    def(
        m::MAKE_PICTURE_REFERENCE_SET,
        "Change a reference's role or pixel setting, or remove it. Select a reference by its index. send_pixels: false uses its measured words",
        r#"{"index":"integer","role?":"style|shape|colours","send_pixels?":"bool","remove?":"bool"}"#,
        PICTURE_DRAFT,
        r#"{"index":0,"role":"colours"}"#,
    ),
    def(
        m::MAKE_PICTURE_QUOTE,
        "Read the source, image count, size, source limits and use count before starting generation. Makes nothing",
        "{}",
        r#"{"source":"string","account":"string","count":"integer","alternatives":"integer","size":"[w,h]","used_by":"integer|null","cost":"number (USD)|null","map_available":"bool","limitation":"string|null"}"#,
        "{}",
    ),
    def(
        m::MAKE_PICTURE_START,
        "Generate the pictures in the current draft. Read make.picture.quote first. The API refuses to send protected pixels with ai.disc_upload. Use words_only for measurements of protected references, or have the person pick the pictures and press Make in Studio",
        r#"{"words_only?":"bool (use words for protected references)"}"#,
        r#"{"id":"integer","state":"running"}"#,
        r#"{"words_only":true}"#,
    ),
    def(
        m::MAKE_PICTURE_RESULT,
        "Read a run by id, or the current draft's run. When it finishes, see the fitted pictures and the material preview before Keep",
        r#"{"id?":"integer"}"#,
        PICTURE_RESULT,
        r#"{"id":1}"#,
    ),
    def(
        m::MAKE_PICTURE_PICK,
        "Preview one finished alternative without keeping it. Index zero is the first result after Before. A material's maps form a single result",
        r#"{"id?":"integer","index":"integer (zero-based)"}"#,
        PICTURE_RESULT,
        r#"{"index":1}"#,
    ),
    def(
        m::MAKE_PICTURE_STOP,
        "Stop the current or named picture run. A result that has already finished stays available",
        r#"{"id?":"integer"}"#,
        PICTURE_RESULT,
        "{}",
    ),
    def(
        m::MAKE_PICTURE_MORE,
        "Add the selected result as a reference to the draft. This sends nothing and starts no job",
        r#"{"id?":"integer"}"#,
        PICTURE_DRAFT,
        "{}",
    ),
    def(
        m::MAKE_PICTURE_KEEP,
        "The owner's Keep. Import the previewed result into its destination, with provenance, or replace its target in place. Confirm the use count when asked by passing accept_used_by",
        r#"{"id?":"integer","accept_used_by?":"integer"}"#,
        r#"{"package":"string","map":"string|null","pictures":"[{role,tag,item,source,image,size,format,mips,usage}]","material":"path|null","provenance":"path|null","provenance_files":"[path]","change":"object","reload":"bool"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::MAKE_LIKE,
        "Make one like this: measure a bitmap image of the open map (size, format, mips, palette, stroke weight, transparency), cut a brief and start `n` candidates (default 3) with the default image source at the original's size. A Halo 2 asset takes the art bible's approved image cards (`reference.brief`); an asset of another game takes none unless `cards` names some, and `source` says which style source the brief used. The original's pixels are never sent: no reference goes with a job, the brief is words and numbers, and the original's PNG is kept under <data>/reference/make/ where a briefed job refuses it. Answers the set at once; make.like.result has the candidates and, when all have finished, a sheet with the original and the candidates side by side at game size. The owner's Keep is make.like.keep",
        r#"{"bitmap":"string","image?":"integer","n?":"integer (1 to 4)","notes?":"string (what the new picture is)","game?":"halo1|halo2|halo3 (default: the bitmap's tag path)","cards?":"[string] (card ids)"}"#,
        r#"{"set":"integer","state":"running","game":"string","source":"{kind: cards|traits, game, note, cards, brief, dropped}","cite":"string","traits":"object","prompt":"string","jobs":"[integer]"}"#,
        r#"{"bitmap":"floor","n":2}"#,
    ),
    def(
        m::MAKE_LIKE_RESULT,
        "A make.like set (the newest without `set`): its state, the measured traits, the style source with the cards cited, each candidate's picture, and the sheet (`scale` times game size, default 1) once every candidate has finished. `sheet_state` is pending, ready, failed (with `sheet_error`; it is built again only after Compare again on the Make page) or none (no candidate made a picture). A failed candidate carries the generator's `error` and `why`",
        r#"{"set?":"integer","scale?":"integer (1 to 8)"}"#,
        r#"{"set":"integer","state":"running|done|failed","traits":"object","source":"object","cite":"string","original":"{path}","candidates":"[{index,job,state,path?,size?,error?,why?}]","sheet":"path|null","sheet_state":"pending|ready|failed|none","sheet_error":"string|null","kept":"object|null"}"#,
        r#"{"scale":1}"#,
    ),
    def(
        m::MAKE_LIKE_KEEP,
        "The owner's Keep (refused to the assistant): candidate `candidate` of a set into a local package as a `bitmap` item for `tag` (import.bitmap's rules: interface art is one linear ARGB8888 image, any other picture is DXT with its mips when its sides are powers of two), with <name>.provenance.json beside the source naming the brief, cards, prompt and generator. The answer is import.bitmap's with `cite`",
        r#"{"set":"integer","candidate":"integer","package":"string","tag":"string (the bitm path)"}"#,
        r#"{"package":"string","tag":"string","source":"string","provenance":"string|null","cite":"string"}"#,
        r#"{"set":1,"candidate":0,"package":"mine","tag":"ui\\made"}"#,
    ),
    def(
        m::MAKE_CODE_ASK,
        "Make with code, step one: the request for a generator script for `name` (a `bitmap` or a `sound`): the script contract, where the script goes (`script`, default <data>/studio/make/scripts/<name>.go, or <package>/generators/<name>.go with `pack`), and with `like` the measured traits of a bitmap image and the style source (as make.like). Written to <data>/studio/make/request-<name>/request.md. With `send` it is also sent into the assistant session (rush session send); the assistant itself reads the `request` it is answered",
        r#"{"name":"string (lowercase, digits, - _)","kind?":"bitmap|sound","pack?":"string (a local package's id)","script?":"string (a path)","like?":"{bitmap, image?}","notes?":"string","game?":"halo1|halo2|halo3","cards?":"[string]","send?":"boolean"}"#,
        r#"{"name":"string","kind":"string","script":"string","request":"string","source":"object|null","sent":"boolean"}"#,
        r#"{"name":"badge","like":{"bitmap":"floor"}}"#,
    ),
    def(
        m::MAKE_CODE_PARAMS,
        "Run a generator script's --describe in the sandbox: its output (`png` or `wav`) and the params it exposes (name, label, type float|int|bool|choice|color, min, max, default, options), which the Make page has a control for each of. Refused where the system has no sandbox for it",
        r#"{"script":"string (a path)"}"#,
        r#"{"script":"string","output":"png|wav","params":"[{name,label,type,min,max,default,options}]"}"#,
        r#"{"script":"$OUT/gen.go"}"#,
    ),
    def(
        m::MAKE_CODE_RUN,
        "Run a generator script with `values` (param name to value, over its defaults) in a sandbox that reads anything, writes only the run's output directory and has no network (60 seconds, 64 MiB). Answers the run's id at once; make.code.result has the preview (out.png or out.wav). Values out of a param's range, or for a param the script does not have, are INVALID_PARAMS. Studio runs the newest run again when the script file changes",
        r#"{"script":"string (a path)","name?":"string","values?":"object"}"#,
        r#"{"id":"integer","state":"running"}"#,
        r#"{"script":"$OUT/gen.go"}"#,
    ),
    def(
        m::MAKE_CODE_RESULT,
        "A script run (the newest without `id`): state, the output (path, size or frames), the script's log, its params and values, and on failure `error` (sandbox_unavailable, no_toolchain, failed, timeout, no_output, bad_output) with `why` and the log",
        r#"{"id?":"integer"}"#,
        r#"{"id":"integer","state":"running|done|failed","output?":"object","log?":"string","error?":"string","why?":"string","params":"[param]","values":"object"}"#,
        r#"{"id":1}"#,
    ),
    def(
        m::MAKE_CODE_KEEP,
        "The owner's Keep (refused to the assistant): a finished run's output imported as a bitmap (png) or sound (wav) item for `tag`, and its script, parameter values and a <name>.generator.json (script digest, params, output) in the asset's own recipe folder, generators/<source file without extension>/ (generators/bitmaps/rust/ for bitmaps/rust.png), so the asset is remade from the script. Both are written or neither: a failed import leaves the folder as it was. A recipe already in that folder is REFUSED unless `replace`; a script edited since the run is REFUSED (run it again)",
        r#"{"id":"integer","package":"string","tag":"string","replace?":"bool"}"#,
        r#"{"package":"string","tag":"string","generator":"{dir, script, params}"}"#,
        r#"{"id":1,"package":"mine","tag":"ui\\made"}"#,
    ),
];

impl Provider for AssetMaker {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            m::MAKE_STAGE => stage(app, &p),
            m::MAKE_KINDS => kinds(app, &p),
            m::MAKE_PICTURE_OPEN => picture_open(app, &p),
            m::MAKE_PICTURE_DRAFT => picture_draft(app, &p),
            m::MAKE_PICTURE_REFERENCE_ADD => picture_reference_add(app, &p),
            m::MAKE_PICTURE_REFERENCE_SET => picture_reference_set(app, &p),
            m::MAKE_PICTURE_QUOTE => app.make_picture_quote().map_err(picture_refusal),
            m::MAKE_PICTURE_START => picture_start(app, &p),
            m::MAKE_PICTURE_RESULT => picture_result(app, &p),
            m::MAKE_PICTURE_PICK => picture_pick(app, &p),
            m::MAKE_PICTURE_STOP => picture_stop(app, &p),
            m::MAKE_PICTURE_MORE => picture_more(app, &p),
            m::MAKE_PICTURE_KEEP => picture_keep(app, &p),
            m::MAKE_LIKE => like(app, &p),
            m::MAKE_LIKE_RESULT => like_result(app, &p),
            m::MAKE_LIKE_KEEP => like_keep(app, &p),
            m::MAKE_CODE_ASK => code_ask(app, &p),
            m::MAKE_CODE_PARAMS => code_params(app, &p),
            m::MAKE_CODE_RUN => code_run(app, &p),
            m::MAKE_CODE_RESULT => code_result(app, &p),
            m::MAKE_CODE_KEEP => code_keep(app, &p),
            _ => return None,
        })
    }
}

fn bad(m: impl Into<String>) -> agent_proto::RpcError {
    err(code::INVALID_PARAMS, m)
}

fn refused(e: String) -> agent_proto::RpcError {
    if e.starts_with("no map") {
        err(code::NO_DOCUMENT, e)
    } else if e.starts_with("no image") || e.contains("not a bitmap") || e.contains("no bitmap") || e.starts_with("image ") {
        bad(e)
    } else {
        err(code::REFUSED, e)
    }
}

fn picture_refusal(why: String) -> agent_proto::RpcError {
    if why.starts_with("ai.disc_upload") {
        let mut e = err(code::REFUSED, why);
        e.data = Some(json!({"error": "ai.disc_upload"}));
        e
    } else {
        refused(why)
    }
}

fn draft(app: &App) -> Result<&Draft, agent_proto::RpcError> {
    app.maker.ui.picture.as_ref().ok_or_else(|| err(code::REFUSED, "Open a draft with make.picture.open first"))
}

fn draft_json(d: &Draft) -> Value {
    let references: Vec<_> = d.references.iter().enumerate().map(|(index, r)| {
        json!({
            "index": index,
            "name": r.name,
            "role": r.role,
            "thumbnail": r.path,
            "protected": r.words_only,
            "send_pixels": r.send_pixels,
            "picked": r.picked,
        })
    }).collect();
    json!({
        "target": d.target,
        "update": d.update,
        "notes": d.notes,
        "tag": d.tag,
        "package": d.package,
        "map_only": d.map_only,
        "size": d.size,
        "view": if d.flat { "flat" } else { "model" },
        "before": d.before,
        "part": d.part,
        "rect": d.rect,
        "run": d.run,
        "references": references,
    })
}

fn target_param(p: &P) -> Result<Option<Target>, agent_proto::RpcError> {
    p.get("target")
        .map(|v| serde_json::from_value(v.clone()).map_err(|why| bad(format!("target: {why}"))))
        .transpose()
}

fn role_param(p: &P) -> Result<Option<Role>, agent_proto::RpcError> {
    match p.opt_str("role")? {
        Some("style") => Ok(Some(Role::Style)),
        Some("shape") => Ok(Some(Role::Shape)),
        Some("colours") => Ok(Some(Role::Colours)),
        Some(_) => Err(bad("role: style, shape or colours")),
        None => Ok(None),
    }
}

fn picture_open(app: &mut App, p: &P) -> Reply {
    let target = target_param(p)?;
    let update = p.bool("update")?;
    if update && target.is_none() {
        return Err(bad("update needs a target"));
    }
    let rect = p.get("rect")
        .map(|value| serde_json::from_value::<[u32; 4]>(value.clone()).map_err(|_| bad("rect: [x,y,w,h] in pixels")))
        .transpose()?;
    app.make_picture_open_rect(target, update, rect).map_err(picture_refusal)?;
    let d = draft_mut(app)?;
    for r in d.references.iter_mut().chain(d.original.iter_mut()) {
        r.picked = false;
    }
    Ok(draft_json(d))
}

fn picture_draft(app: &mut App, p: &P) -> Reply {
    let notes = p.opt_str("notes")?;
    let tag = p.opt_str("tag")?;
    let package = p.opt_str("package")?;
    let map_only = p.get("map_only").map(|_| p.bool("map_only")).transpose()?;
    let before = p.get("before").map(|_| p.bool("before")).transpose()?;
    let flat = match p.opt_str("view")? {
        Some("flat") => Some(true),
        Some("model") => Some(false),
        Some(_) => return Err(bad("view: model or flat")),
        None => None,
    };
    let size = p.get("size")
        .map(|v| {
            let invalid = || bad("size: two whole numbers from 1 to 4096");
            let [w, h] = serde_json::from_value::<[u32; 2]>(v.clone()).map_err(|_| invalid())?;
            if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
                return Err(invalid());
            }
            Ok((w, h))
        })
        .transpose()?;
    let size_set = p.0.get("size").is_some();
    let d = draft(app)?;
    if size_set && d.target.is_some() {
        return Err(bad("The target fixes the picture's size"));
    }
    if before == Some(true) && d.original.is_none() {
        return Err(err(code::REFUSED, "This draft has no original picture"));
    }
    if size_set && d.size != size
        && let Some(id) = d.run
        && app.make_picture_result(id).map_err(picture_refusal)?["state"] == "running"
    {
        return Err(err(code::REFUSED, "Stop the current run or let it finish before changing the size"));
    }
    if p.0.get("part").is_some() {
        app.make_picture_part(p.opt_usize("part")?).map_err(picture_refusal)?;
    }
    let d = draft_mut(app)?;
    if let Some(flat) = flat {
        d.flat = flat;
    }
    if let Some(before) = before {
        d.before = before;
    }
    if let Some(notes) = notes.filter(|notes| *notes != d.notes.as_str()) {
        d.notes = notes.to_owned();
    }
    if size_set && d.size != size {
        d.size = size;
        d.run = None;
        d.ready = false;
        d.before = false;
    }
    if let Some(tag) = tag {
        d.tag = tag.to_owned();
    }
    if let Some(package) = package {
        d.package = package.to_owned();
    }
    if let Some(map_only) = map_only {
        d.map_only = map_only;
    }
    Ok(draft_json(d))
}

fn draft_mut(app: &mut App) -> Result<&mut Draft, agent_proto::RpcError> {
    app.maker.ui.picture.as_mut().ok_or_else(|| err(code::REFUSED, "Open a draft with make.picture.open first"))
}

fn picture_reference_add(app: &mut App, p: &P) -> Reply {
    let role = role_param(p)?.unwrap_or(Role::Style);
    draft(app)?;
    match (target_param(p)?, p.opt_str("file")?) {
        (Some(target), None) => app.make_picture_add(target, role),
        (None, Some(file)) => app.make_picture_add_file(std::path::Path::new(file), role),
        _ => return Err(bad("Give one reference: target or file")),
    }.map_err(picture_refusal)?;
    added_by_api(app)
}

/// A file or tag from a call has no owner pick, even when its pixels
/// are requested. Only the person at the window can make that choice.
fn added_by_api(app: &mut App) -> Reply {
    let d = draft_mut(app)?;
    if let Some(r) = d.references.last_mut() {
        r.picked = false;
    }
    Ok(draft_json(d))
}

fn picture_reference_set(app: &mut App, p: &P) -> Reply {
    let index = usize::try_from(p.u64("index")?).map_err(|_| bad("index is too large"))?;
    let remove = p.bool("remove")?;
    let role = role_param(p)?;
    let send_pixels = p.get("send_pixels").map(|_| p.bool("send_pixels")).transpose()?;
    if remove == (role.is_some() || send_pixels.is_some()) {
        return Err(bad("Change the role or pixels, or remove the reference"));
    }
    let d = draft_mut(app)?;
    let r = d.references.get_mut(index).ok_or_else(|| bad(format!("no reference at index {index}")))?;
    if remove {
        d.references.remove(index);
    } else {
        if let Some(role) = role {
            r.role = role;
        }
        if let Some(send_pixels) = send_pixels {
            if send_pixels {
                r.picked = false;
            }
            r.send_pixels = send_pixels;
        }
    }
    Ok(draft_json(d))
}

fn picture_start(app: &mut App, p: &P) -> Reply {
    let id = if p.bool("words_only")? {
        app.make_picture_start_words()
    } else {
        app.make_picture_start()
    }.map_err(picture_refusal)?;
    Ok(json!({"id": id, "state": "running"}))
}

fn picture_run(app: &App, p: &P) -> Result<u64, agent_proto::RpcError> {
    if let Some(id) = p.opt_u64("id")? {
        return Ok(id);
    }
    draft(app)?.run.ok_or_else(|| err(code::REFUSED, "The draft has no run yet"))
}

fn picture_result(app: &mut App, p: &P) -> Reply {
    let id = picture_run(app, p)?;
    app.make_picture_result(id).map_err(picture_refusal)
}

fn picture_pick(app: &mut App, p: &P) -> Reply {
    let id = picture_run(app, p)?;
    app.make_picture_pick(id, p.usize("index")?).map_err(picture_refusal)?;
    app.make_picture_result(id).map_err(picture_refusal)
}

fn picture_stop(app: &mut App, p: &P) -> Reply {
    let id = picture_run(app, p)?;
    app.make_picture_stop(id).map_err(picture_refusal)?;
    app.make_picture_result(id).map_err(picture_refusal)
}

fn picture_more(app: &mut App, p: &P) -> Reply {
    let id = picture_run(app, p)?;
    app.make_picture_more(id).map_err(picture_refusal)?;
    added_by_api(app)
}

fn picture_keep(app: &mut App, p: &P) -> Reply {
    let id = picture_run(app, p)?;
    let accepted = p.opt_u64("accept_used_by")?
        .map(|n| usize::try_from(n).map_err(|_| bad("accept_used_by is too large")))
        .transpose()?;
    app.make_picture_keep(id, accepted).map_err(picture_refusal)
}

fn game_param(p: &P, name: &str) -> Result<String, agent_proto::RpcError> {
    match p.opt_str("game")? {
        Some(g @ ("halo1" | "halo2" | "halo3")) => Ok(g.to_owned()),
        Some(g) => Err(bad(format!("game: halo1, halo2 or halo3, not {g:?}"))),
        None => Ok(super::tag_search::game_of(name).to_owned()),
    }
}

fn cards_param(p: &P) -> Result<Option<Vec<String>>, agent_proto::RpcError> {
    match p.get("cards") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(|x| x.as_str().map(str::to_owned)).collect())
            .map(Some)
            .ok_or_else(|| bad("cards: a list of card ids")),
    }
}

/// The brief for an asset of `game`: Halo 2's cards by default, another
/// game's only when `cards` names some. `(brief, why none)`.
fn brief_for(
    app: &mut App,
    game: &str,
    cards: Option<Vec<String>>,
) -> (Option<reference_kit::brief::Brief>, Option<String>) {
    if game != "halo2" && cards.is_none() {
        return (None, None);
    }
    match super::reference::image_brief(app, cards) {
        Ok(b) => (b, None),
        Err(e) => (None, Some(e.message)),
    }
}

fn image_param(p: &P) -> Result<usize, agent_proto::RpcError> {
    Ok(p.opt_usize("image")?.unwrap_or(0))
}

fn stage(app: &mut App, p: &P) -> Reply {
    use crate::app::new_asset::KINDS;
    let kind = p.opt_str("kind")?.map(|id| {
        KINDS.iter().position(|k| k.id == id).ok_or_else(|| bad("Choose texture, icon, decal or sprite"))
    }).transpose()?;
    let package = p.opt_str("package")?;
    let name = p.opt_str("name")?;
    app.stage_picture(std::path::Path::new(p.str("file")?)).map_err(refused)?;
    let form = &mut app.new_asset.form;
    if let Some(n) = kind { form.kind = n; }
    if let Some(id) = package { form.package = id.to_owned(); }
    if let Some(name) = name { form.name = name.to_owned(); }
    app.open_page("make").map_err(refused)?;
    app.maker.ui.route = crate::asset_maker::Route::File;
    app.maker.ui.said = None;
    let file = app.new_asset.staged.as_ref().ok_or_else(|| bad("Choose a picture first"))?;
    let tag = app.staged_target();
    Ok(json!({
        "file": file.file, "size": [file.width, file.height], "alpha": file.alpha,
        "package": app.staged_package(), "tag": tag.as_ref().ok(), "why": tag.as_ref().err(),
    }))
}

fn kinds(app: &mut App, p: &P) -> Reply {
    use crate::app::asset_maker::{MakeKind, MakeRoute};
    let only = match p.opt_str("kind")? {
        Some(k) => Some(MakeKind::of(k).ok_or_else(|| bad(format!("kind: bitmap, sound, model, shader, material or effect, not {k:?}")))?),
        None => None,
    };
    let cells = app.make_capabilities(true);
    let cell = |k, r| cells.iter().find(|c| c.kind == k && c.route == r).map(|c| c.json());
    let kinds: Vec<Value> = MakeKind::ALL
        .into_iter()
        .filter(|k| only.is_none_or(|o| o == *k))
        .map(|k| json!({"kind": k.id(), "label": k.label(), "classic": cell(k, MakeRoute::Classic), "ai": cell(k, MakeRoute::Ai)}))
        .collect();
    Ok(json!({"kinds": kinds, "source": app.imagegen.source_name()}))
}

fn like(app: &mut App, p: &P) -> Reply {
    let bitmap = p.str("bitmap")?.to_owned();
    let n = p.opt_usize("n")?.unwrap_or(3);
    if !(1..=crate::asset_maker::MAX_CANDIDATES).contains(&n) {
        return Err(bad(format!("n: 1 to {}", crate::asset_maker::MAX_CANDIDATES)));
    }
    let name = app.make_bitmap_name(&bitmap).map_err(refused)?;
    let game = game_param(p, &name)?;
    let (brief, brief_error) = brief_for(app, &game, cards_param(p)?);
    let req = LikeRequest {
        bitmap,
        image: image_param(p)?,
        n,
        notes: p.opt_str("notes")?.map(str::to_owned),
        game: game.clone(),
        brief,
        brief_error,
    };
    let id = app.make_like_start(req).map_err(refused)?;
    let set = app.maker.set(id).expect("just started");
    Ok(json!({
        "set": id, "state": "running", "game": game,
        "source": set.source.json(), "cite": set.source.cite(),
        "traits": set.traits.json(), "prompt": set.prompt, "jobs": set.jobs,
    }))
}

fn like_result(app: &mut App, p: &P) -> Reply {
    let scale = p.opt_usize("scale")?.unwrap_or(1);
    if !(1..=8).contains(&scale) {
        return Err(bad("scale: 1 to 8"));
    }
    app.make_like_report(p.opt_u64("set")?, scale as u32).map_err(|e| err(code::REFUSED, e))
}

fn like_keep(app: &mut App, p: &P) -> Reply {
    app.make_like_keep(p.u64("set")?, p.usize("candidate")?, p.str("package")?, p.str("tag")?)
        .map_err(super::import::copy_error)
}

fn name_param(p: &P) -> Result<String, agent_proto::RpcError> {
    let name = p.str("name")?;
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_');
    if ok { Ok(name.to_owned()) } else { Err(bad(format!("name: lowercase letters, digits, - and _, not {name:?}"))) }
}

fn code_ask(app: &mut App, p: &P) -> Reply {
    let name = name_param(p)?;
    let kind = p.opt_str("kind")?.unwrap_or("bitmap");
    if kind != "bitmap" && kind != "sound" {
        return Err(bad("kind: bitmap or sound"));
    }
    let ext = "go";
    let script: PathBuf = match (p.opt_str("script")?, p.opt_str("pack")?) {
        (Some(s), _) => PathBuf::from(s),
        (None, Some(pack)) => crate::app::sound_import::package_dir(&app.data_root(), pack)
            .map_err(super::import::copy_error)?
            .join("generators")
            .join(format!("{name}.{ext}")),
        (None, None) => app.data_root().join("studio").join("make").join("scripts").join(format!("{name}.{ext}")),
    };
    let like = match p.get("like") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let lp = P(v);
            let bitmap = lp.str("bitmap")?.to_owned();
            let image = image_param(&lp)?;
            let tag = app.make_bitmap_name(&bitmap).map_err(refused)?;
            let game = game_param(p, &tag)?;
            let (brief, _) = brief_for(app, &game, cards_param(p)?);
            Some((bitmap, image, game, brief))
        }
    };
    let (text, source) = app
        .make_code_ask(
            &name,
            kind,
            &script,
            like.as_ref().map(|(b, i, g, br)| (b.as_str(), *i, g.as_str(), br.clone())),
            p.opt_str("notes")?,
        )
        .map_err(refused)?;
    let sent = if p.bool("send").unwrap_or(false) {
        app.ask_assistant(text.clone()).map_err(|e| err(code::REFUSED, e))?;
        true
    } else {
        false
    };
    Ok(json!({
        "name": name, "kind": kind, "script": script.display().to_string(),
        "request": text, "source": source.map(|s| s.json()), "sent": sent,
    }))
}

fn run_error(e: crate::asset_maker::code::RunError) -> agent_proto::RpcError {
    let c = match e.kind {
        "bad_params" => code::INVALID_PARAMS,
        "sandbox_unavailable" => code::REFUSED,
        _ => code::FAILED,
    };
    let mut r = err(c, format!("{}: {}", e.kind, e.why));
    r.data = Some(json!({"error": e.kind, "log": e.log}));
    r
}

fn code_params(app: &mut App, p: &P) -> Reply {
    let script = PathBuf::from(p.str("script")?);
    let d = app.make_code_params(&script).map_err(run_error)?;
    Ok(json!({
        "script": script.display().to_string(),
        "output": d.output,
        "params": d.params.iter().map(|x| x.json()).collect::<Vec<_>>(),
    }))
}

fn code_run(app: &mut App, p: &P) -> Reply {
    let script = PathBuf::from(p.str("script")?);
    let name = p
        .opt_str("name")?
        .map(str::to_owned)
        .or_else(|| script.file_stem().and_then(|s| s.to_str()).map(str::to_owned))
        .unwrap_or_default();
    let values: Map<String, Value> = match p.get("values") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(m)) => m.clone(),
        Some(_) => return Err(bad("values: an object of param name to value")),
    };
    let id = app.make_code_run(&script, &name, &values).map_err(run_error)?;
    Ok(json!({"id": id, "state": "running"}))
}

fn code_result(app: &mut App, p: &P) -> Reply {
    app.make_code_report(p.opt_u64("id")?).map_err(|e| err(code::REFUSED, e))
}

fn code_keep(app: &mut App, p: &P) -> Reply {
    let replace = if p.has("replace") { p.bool("replace")? } else { false };
    app.make_code_keep(p.u64("id")?, p.str("package")?, p.str("tag")?, replace).map_err(super::import::copy_error)
}
