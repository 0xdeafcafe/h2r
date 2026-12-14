//! `codex.*`: Studio's link to the user's Codex account
//! (docs/apps/studio/codex-link.md; the window's Content > New picture > Codex). Whether
//! the CLI is installed and who is signed in, the model, sign-in and
//! sign-out, and a test picture. Studio never reads Codex's credentials:
//! it asks the CLI. `codex.sign_in` and `codex.sign_out` change the
//! owner's account, so they are the owner's (`scope::OWNER_ONLY`).

use agent_proto::RpcError;
use serde_json::{Value, json};
use studio_proto::code;

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::new_asset::NewError;
use crate::codex_link::LinkError;

/// The `codex.*` provider.
pub struct CodexApi;

const STATUS_SHAPE: &str = r#"{"installed":"boolean","version":"string|null","signed_in":"boolean","ready":"boolean","account":"{kind: chatgpt|api_key|other, label}|null","said":"string","signing_in":"boolean","sign_in_note":"string|null","model":"{chosen: string|null, from: settings|env|default, suggested: [string]}","problem":"string|null","fix":"string|null (what to do when Codex cannot make a picture)","program":"string","image_source":"string","test":"{id,state,path?,error?,why?,fix?}|null"}"#;

const METHODS: &[MethodDef] = &[
    def(
        "codex.status",
        "The link to Codex: whether the CLI is installed (its version), whether it is signed in and with what kind of account (`codex login status`, never the credentials), the model pictures are made with, whether a sign-in is open in the browser, the image source in use and the last test picture. `fix` says what to do when Codex cannot make a picture. A read within the last minute is reused unless `refresh`. The same rows are in ai.providers under `codex`",
        r#"{"refresh?":"boolean"}"#,
        STATUS_SHAPE,
        "{}",
    ),
    def(
        "codex.model",
        "Choose the Codex model that drives the picture tool, saved in Studio's settings (<data>/studio/codex.json) over `H2_IMAGEGEN_CODEX_MODEL`; an empty string is Codex's own default. Without `model` it only reads. Answers codex.status",
        r#"{"model?":"string (letters, digits, - . _ : /; empty for Codex's default)"}"#,
        STATUS_SHAPE,
        r#"{"model":"gpt-6.2-astra"}"#,
    ),
    def(
        "codex.sign_in",
        "The owner's sign-in (refused to the Chat): runs `codex login`, which opens the browser for ChatGPT's sign-in and ends when the user finishes there. Studio notices (codex.status `signing_in`, then `signed_in`). `cancel` stops one that is open. Refused with codex.missing when the CLI is not installed, codex.busy when a sign-in is already open",
        r#"{"cancel?":"boolean"}"#,
        r#"{"started":"boolean","cancelled":"boolean","note":"string"}"#,
        "{}",
    ),
    def(
        "codex.sign_out",
        "The owner's sign-out (refused to the Chat): runs `codex logout`. Answers codex.status",
        "{}",
        STATUS_SHAPE,
        "{}",
    ),
    def(
        "codex.test",
        "Make one tiny picture (64 by 64) through the image source in use to see that Codex is installed, signed in and can draw. Answers the image job's id at once; codex.status `test` and image.result have the outcome. Refused with the fix (codex.missing, codex.signed_out) before a job that would only fail",
        "{}",
        r#"{"id":"integer","state":"running","source":"string"}"#,
        "{}",
    ),
];

impl Provider for CodexApi {
    fn methods(&self) -> Vec<MethodDef> {
        METHODS.to_vec()
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        if !method.starts_with("codex.") {
            return None;
        }
        let p = P(params);
        Some(match method {
            "codex.status" => p.bool("refresh").map(|refresh| app.codex_status_json(refresh)),
            "codex.model" => model(app, &p),
            "codex.sign_in" => sign_in(app, &p),
            "codex.sign_out" => sign_out(app),
            "codex.test" => test(app),
            _ => return None,
        })
    }
}

/// A link failure as a refusal: its name in `data.error`, the fix in the
/// message.
pub(super) fn link_error(e: LinkError) -> RpcError {
    let mut r = err(code::REFUSED, e.to_string());
    r.data = Some(json!({"error": e.kind, "fix": e.message}));
    r
}

/// An asset or test refusal.
pub(super) fn new_error(e: NewError) -> RpcError {
    match e {
        NewError::Params(m) => err(code::INVALID_PARAMS, m),
        NewError::Codex(l) => link_error(l),
        NewError::Refused(m) if m.starts_with("no map") => err(code::NO_DOCUMENT, m),
        NewError::Refused(m) => err(code::REFUSED, m),
    }
}

fn model(app: &mut App, p: &P) -> Reply {
    app.codex_settings();
    if let Some(m) = p.opt_str("model")? {
        app.codex
            .set_model(Some(m))
            .map_err(|e| err(code::INVALID_PARAMS, e))?;
        // The picture tool's next run uses it: the source reads the link.
        let line = format!("Codex model: {}", app.codex.model().as_deref().unwrap_or("Codex's default"));
        app.info(line);
    }
    Ok(app.codex_status_json(false))
}

fn sign_in(app: &mut App, p: &P) -> Reply {
    app.codex_settings();
    if p.bool("cancel")? {
        let cancelled = app.codex.cancel_sign_in();
        let note = if cancelled { "the sign-in was stopped" } else { "no sign-in was open" };
        return Ok(json!({"started": false, "cancelled": cancelled, "note": note}));
    }
    let note = app.codex.sign_in().map_err(link_error)?;
    Ok(json!({"started": true, "cancelled": false, "note": note}))
}

fn sign_out(app: &mut App) -> Reply {
    app.codex_settings();
    let st = app.codex.sign_out().map_err(link_error)?;
    Ok(app.codex_json(&st))
}

fn test(app: &mut App) -> Reply {
    let id = app.codex_test().map_err(new_error)?;
    Ok(json!({"id": id, "state": "running", "source": app.imagegen.source_name()}))
}
