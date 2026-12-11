//! `asset.kinds`, `asset.new`, `asset.new.result`, `asset.new.keep`: New
//! asset (docs/apps/studio/new-asset.md). Pick a kind, say what it shows,
//! the image source in use (Codex by default) makes it at the kind's size;
//! `asset.new.keep` is the owner's: it imports the picture into a local
//! package as a `bitmap` item (`scope::OWNER_ONLY`).

use serde_json::{Value, json};
use studio_proto::code;

use super::codex::new_error;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::new_asset::{KINDS, NOT_MADE, NewRequest};

/// The `asset.new*` provider.
pub struct NewAssetApi;

const ASSET_SHAPE: &str = r#"{"id":"integer (the picture's job)","state":"running|done|failed","kind":"string","name":"string","tag":"string (the bitm path it takes)","package":"string|null","prompt":"string","cite":"string|null","source":"string","kept":"{package,tag}|null","path?":"string (the picture, a PNG at the kind's size)","size?":"[w,h]","generator?":"string","error?":"missing|unauthenticated|quota|no_image|failed","why?":"string","fix?":"string|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        "asset.kinds",
        "What New asset makes: each kind's id, size, whether it has a clear background, the folder of its tag and a line on what it is for; the kinds it does not make (a model) and why; the image source in use and, for Codex, whether it can make a picture now (`codex`, with the fix)",
        "{}",
        r#"{"kinds":"[{id,label,about,size,alpha,folder}]","not_made":"[{kind,why}]","source":"string","codex":"{ready,fix}|null","packages":"[string] (local packages a picture can be kept in)","target":"string|null"}"#,
        "{}",
    ),
    def(
        "asset.new",
        "Start a picture asset: `kind` (texture, icon, decal or sprite) and `prompt` (what it shows) make an image job at the kind's size (or `size`) with the image source in use, Codex by default. No reference goes with it, so nothing of the disc is sent; `brief` is the sha256 of a reference.brief and steers it as in image.generate. Refused with the fix (codex.missing, codex.signed_out) when Codex is not installed or signed out. Answers the asset at once; asset.new.result has the picture, asset.new.keep (the owner's) puts it in a package",
        r#"{"kind":"texture|icon|decal|sprite","prompt":"string","name?":"string (letters, digits, - _; made from the prompt)","package?":"string (a local package's id; default the edit target)","size?":"[w,h]","brief?":"string (a reference.brief sha256)"}"#,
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
        "asset.new.keep",
        "The owner's Keep (refused to the Chat): the made picture into a local package as a `bitmap` item for `tag` (default the asset's own, `<folder>\\<name>`), with <name>.provenance.json beside its source naming the prompt, the generator and the brief. import.bitmap's rules: one linear ARGB8888 image, no mips. `package` defaults to the edit target",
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
            "asset.kinds" => Ok(kinds(app)),
            "asset.new" => new(app, &p),
            "asset.new.result" => result(app, &p),
            "asset.new.keep" => keep(app, &p),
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
    app.new_asset_report(id).map_err(|e| {
        if e.starts_with("no asset") {
            err(code::INVALID_PARAMS, e)
        } else {
            err(code::REFUSED, e)
        }
    })
}

fn keep(app: &mut App, p: &P) -> Reply {
    let package = super::assets::package_or_target(app, p)?;
    app.new_asset_keep(p.opt_u64("id")?, &package, p.opt_str("tag")?)
        .map_err(super::import::copy_error)
}
