//! `asset.kinds`, `asset.new`, `asset.new.result`, `asset.new.keep`,
//! `asset.new.open`, `asset.new.close`: New picture (docs/apps/studio/new-asset.md).
//! Pick a kind, say what it shows,
//! the image source in use (Codex by default) makes it at the kind's size;
//! `asset.new.keep` is the owner's: it imports the picture into a local
//! package as a `bitmap` item (`scope::OWNER_ONLY`).

use serde_json::{Value, json};
use studio_proto::code;

use super::codex::new_error;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::new_asset::{KINDS, Made, NOT_MADE, NewRequest, SCALES, check_target};

/// The `asset.new*` provider.
pub struct NewAssetApi;

const ASSET_SHAPE: &str = r#"{"id":"integer (the picture's job)","state":"running|done|failed","kind":"string","name":"string","tag":"string (the bitm path it takes)","package":"string|null","prompt":"string","cite":"string|null","source":"string","kept":"{package,tag}|null","path?":"string (the picture, a PNG at the kind's size)","size?":"[w,h]","generator?":"string","error?":"missing|unauthenticated|quota|no_image|failed","why?":"string","fix?":"string|null","conflict?":"string|null (asset.new.result: why Keep would refuse it in its package)"}"#;

const MODEL_STATE: &str = r#"{"state":"idle|running|stopping|stopped|done|failed","id?":"integer for job.log and job.stop","asset?":"string","package?":"string","source?":"codex|claude|recipe","step?":"progress or reason","attempt?":"integer","limit?":"integer","result?":"{file,recipe,colour,views:[{view,overlap,too_big,too_small,picture}],matched,attempt,triangles,parts,notes,last_fault,change} or null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        "asset.model.build",
        "Build the asset from its picked concept and scaled four-view sheet. The source is Claude when selected for pictures, otherwise Codex. Use source recipe to build a local YAML file, or rebuild its saved recipe. Stop with job.stop. AI refuses pictures made from the game's pictures whenever an agent calls it. A person can press AI from the concept in the window",
        r#"{"asset":"name","package?":"local package id, default edit target","source?":"codex|claude|recipe","recipe?":"path to a local YAML file, for source recipe"}"#,
        MODEL_STATE,
        r#"{"asset":"block"}"#,
    ),
    def(
        "asset.model.state",
        "Progress and result of the most recent model job, including overlap and difference picture paths for each view. The result names files inside the package",
        "{}", MODEL_STATE, "{}",
    ),
    def(
        "asset.kinds",
        "What New picture makes: each kind's id, size, whether it has a clear background, the folder of its tag and a line on what it is for; the kinds it does not make (a model) and why; the image source in use and, for Codex, whether it can make a picture now (`codex`, with the fix)",
        "{}",
        r#"{"kinds":"[{id,label,about,size,alpha,folder}]","not_made":"[{kind,why}]","source":"string","codex":"{ready,fix}|null","packages":"[string] (local packages a picture can be kept in)","target":"string|null"}"#,
        "{}",
    ),
    def(
        "asset.new",
        "Start a picture asset: `kind` (texture, icon, decal or sprite) and `prompt` (what it shows) make an image job at the kind's size (or `size`) with the configured source or an explicit source (codex or claude). Claude makes vector drawings with claude -p. No reference goes with it, so nothing of the disc is sent; `brief` is the sha256 of a reference.brief and steers it as in image.generate. Refused with the fix (codex.missing, codex.signed_out) when Codex is not installed or signed out. Answers the asset at once; asset.new.result has the picture, asset.new.keep (the owner's) puts it in a package. `kind` vehicle, weapon or skybox makes an asset instead (File > New > Asset): it takes `name`, `package` and `from` (one of the game's to start from, `vehi:path`; nothing without), saves it, opens its tab and answers what asset.state does",
        r#"{"kind":"texture|icon|decal|sprite|vehicle|weapon|skybox","prompt?":"string (what a picture shows)","from?":"string","source?":"codex|claude","name?":"string (letters, digits, - _; made from the prompt)","package?":"string (a local package's id; default the edit target)","size?":"[w,h]","brief?":"string (a reference.brief sha256)"}"#,
        ASSET_SHAPE,
        r#"{"kind":"icon","prompt":"a round blue badge"}"#,
    ),
    def(
        "asset.new.result",
        "An asset asset.new started (the newest without `id`): its state, the picture's path and size once made, why it failed with the fix, and where it was kept",
        r#"{"id?":"integer"}"#,
        ASSET_SHAPE,
        "{}",
    ),
    def(
        "asset.new.open",
        "Show the New picture page (File > New picture...), with `kind`, `prompt`, `name`, `package` and `scale` (small, normal or large: half, as is or double the kind's size) filled in when given. Answers the page's fields. The page is the same one a person uses: `prompt` and `brief` go to its Have one made. asset.new makes a picture without it, and what it made waits there to be kept",
        r#"{"kind?":"texture|icon|decal|sprite","prompt?":"string","name?":"string","package?":"string","scale?":"small|normal|large","brief?":"string|null (a reference.brief sha256)"}"#,
        r#"{"open":"boolean","kind":"string","prompt":"string","name":"string","package":"string","scale":"string","brief":"string|null"}"#,
        r#"{"kind":"icon","prompt":"a round blue badge"}"#,
    ),
    def(
        "asset.new.close",
        "Close the New picture window. The picture being made goes on, and asset.new.result still reads it. Answers the window's fields",
        "{}",
        r#"{"open":"boolean","kind":"string","prompt":"string","name":"string","package":"string","scale":"string","brief":"string|null"}"#,
        "{}",
    ),
    def(
        "asset.new.keep",
        "The owner's Keep (refused to the assistant): the made picture into a local package as a `bitmap` item for `tag` (default the asset's own, `<folder>\\<name>`), with <name>.provenance.json beside its source naming the prompt, the generator and the brief. import.bitmap's rules: interface art is one linear ARGB8888 image, any other picture is DXT with its mips when its sides are powers of two. `package` defaults to the asset's own (the one asset.new.result names), else the edit target",
        r#"{"id?":"integer","package?":"string","tag?":"string (the bitm path)"}"#,
        r#"{"package":"string","tag":"string","source":"string","provenance":"string|null","cite":"string|null"}"#,
        r#"{"package":"mine"}"#,
    ),
];

impl Provider for NewAssetApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        Some(match method {
            "asset.model.build" => model_build(app, &p),
            "asset.model.state" => Ok(app.asset_model_state()),
            "asset.kinds" => Ok(kinds(app)),
            "asset.new" => new(app, &p),
            "asset.new.result" => result(app, &p),
            "asset.new.keep" => keep(app, &p),
            "asset.new.open" => open(app, &p),
            "asset.new.close" => {
                app.new_asset.form.open = false;
                Ok(form_json(app))
            }
            _ => return None,
        })
    }
}

fn kinds(app: &mut App) -> Value {
    app.codex_settings();
    let codex = if app.imagegen.source_name() == "codex" {
        app.codex.status_cached().map(|(st, _)| json!({"ready": st.ready(), "fix": st.fix()}))
    } else {
        None
    };
    json!({
        "kinds": KINDS.iter().map(kind_json).collect::<Vec<_>>(),
        "not_made": NOT_MADE.iter().map(|(k, why)| json!({"kind": k, "why": why})).collect::<Vec<_>>(),
        "source": app.imagegen.source_name(),
        "codex": codex,
        "packages": app.new_asset_packages(),
        "target": crate::app::package_doc::target(&app.data_root()),
    })
}

fn kind_json(k: &crate::app::new_asset::AssetKind) -> Value {
    let alpha = if k.alpha == crate::imagegen::Alpha::Opaque { "opaque" } else { "clear background" };
    json!({
        "id": k.id,
        "label": k.label,
        "about": k.about,
        "size": [k.size.0, k.size.1],
        "alpha": alpha,
        "folder": k.folder,
    })
}

fn size(p: &P) -> Result<Option<(u32, u32)>, agent_proto::RpcError> {
    let bad = || err(code::INVALID_PARAMS, "size is [w, h], each 1 to 4096");
    match p.get("size") {
        None => Ok(None),
        Some(v) => match v.as_array().map(Vec::as_slice) {
            Some([w, h]) => match (w.as_u64(), h.as_u64()) {
                (Some(w), Some(h)) if (1..=4096).contains(&w) && (1..=4096).contains(&h) => {
                    Ok(Some((w as u32, h as u32)))
                }
                _ => Err(bad()),
            },
            _ => Err(bad()),
        },
    }
}

fn new(app: &mut App, p: &P) -> Reply {
    if crate::app::asset_docs::kind_of(p.str("kind")?).is_some() {
        return super::asset_flow::make(app, p);
    }
    // A brief's text opens the prompt and its stamp goes in the provenance
    // (docs/apps/studio/visual-bible.md, "For AI asset tools").
    let brief = match p.opt_str("brief")? {
        None => None,
        Some(sha) => {
            let b = super::reference::find_brief(app, sha)?;
            Some((b.text.clone(), b.stamp()))
        }
    };
    let req = NewRequest {
        source: p.opt_str("source")?.map(str::to_owned),
        kind: p.str("kind")?.to_owned(),
        prompt: p.str("prompt")?.to_owned(),
        name: p.opt_str("name")?.map(str::to_owned),
        package: p.opt_str("package")?.map(str::to_owned),
        size: size(p)?,
        brief,
    };
    app.new_asset_start(req).map_err(new_error)
}

fn result(app: &mut App, p: &P) -> Reply {
    let id = p.opt_u64("id")?;
    let mut v = app.new_asset_report(id).map_err(|e| {
        if e.starts_with("no asset") {
            err(code::INVALID_PARAMS, e)
        } else {
            err(code::REFUSED, e)
        }
    })?;
    // Why Keep would refuse it where it was asked to go, before the owner tries.
    let conflict = match (v["package"].as_str(), v["tag"].as_str()) {
        (Some(package), Some(tag)) if v["kept"].is_null() => {
            check_target(&app.data_root(), package, Made::Bitmap, tag).err()
        }
        _ => None,
    };
    v["conflict"] = json!(conflict);
    Ok(v)
}

/// The window's fields as the methods answer them.
fn form_json(app: &App) -> Value {
    let f = &app.new_asset.form;
    json!({
        "open": f.open,
        "kind": KINDS[f.kind.min(KINDS.len() - 1)].id,
        "prompt": f.prompt,
        "name": f.name,
        "package": f.package,
        "scale": SCALES[(i32::from(f.scale) + 1).clamp(0, 2) as usize].to_lowercase(),
        "brief": f.brief,
    })
}

fn open(app: &mut App, p: &P) -> Reply {
    if let Some(id) = p.opt_str("kind")? {
        let at = KINDS
            .iter()
            .position(|k| k.id == id)
            .ok_or_else(|| err(code::INVALID_PARAMS, format!("kind: {}", crate::app::new_asset::kind_ids())))?;
        app.new_asset.form.kind = at;
    }
    if let Some(prompt) = p.opt_str("prompt")? {
        app.new_asset.form.prompt = prompt.to_owned();
    }
    if let Some(name) = p.opt_str("name")? {
        app.new_asset.form.name = name.to_owned();
    }
    if let Some(package) = p.opt_str("package")? {
        app.new_asset.form.package = package.to_owned();
    }
    if let Some(scale) = p.opt_str("scale")? {
        let at = SCALES
            .iter()
            .position(|s| s.eq_ignore_ascii_case(scale))
            .ok_or_else(|| err(code::INVALID_PARAMS, "scale: small, normal or large"))?;
        app.new_asset.form.scale = at as i8 - 1;
    }
    if let Some(v) = p.get("brief") {
        app.new_asset.form.brief = match v.as_str() {
            Some(sha) => {
                super::reference::find_brief(app, sha)?;
                Some(sha.to_owned())
            }
            None => None,
        };
    }
    app.new_asset.form.open = true;
    Ok(form_json(app))
}

fn keep(app: &mut App, p: &P) -> Reply {
    let id = p.opt_u64("id")?;
    let own = match p.opt_str("package")? {
        Some(_) => None,
        None => app.new_asset_package(id),
    };
    let package = match own {
        Some(own) => own,
        None => super::assets::package_or_target(app, p)?,
    };
    app.new_asset_keep(id, &package, p.opt_str("tag")?)
        .map_err(super::import::copy_error)
        .map(|v| super::packages::named(v, &package))
}

fn model_build(app: &mut App, p: &P) -> Reply {
    let asset = p.str("asset")?;
    let package = p.opt_str("package")?.map(str::to_owned)
        .or_else(|| crate::app::package_doc::target(&app.data_root()));
    let source = p.opt_str("source")?;
    let recipe = p.opt_str("recipe")?;
    if let Some(id) = package.as_deref().and_then(|package| app.asset_docs.find(package, asset)).map(|open| open.id) {
        app.asset_save(id).map_err(|why| err(code::REFUSED, why))?;
    }
    let mut params = json!({"asset":asset});
    if let Some(pkg) = package { params["package"] = json!(pkg); }
    if let Some(source) = source { params["source"] = json!(source); }
    if let Some(recipe) = recipe { params["recipe"] = json!(recipe); }
    app.start_job("asset-model", &params).map_err(|why| {
        let protected = why.starts_with("ai.disc_upload");
        let mut error = err(code::REFUSED, why);
        if protected {
            error.data = Some(json!({"error":"ai.disc_upload"}));
        }
        error
    })?;
    Ok(app.asset_model_ai.json())
}
