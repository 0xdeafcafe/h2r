//! `live.*` and `forge.upload`: Studio's sign-in to the h2 Live service and
//! the upload of the open Forge map variant to the signed-in account
//! (docs/apps/studio/agent-api/agent-api.md, "Live account";
//! `app/live_account.rs`). The sign-in key is kept in the macOS Keychain
//! and is in no answer, error or log.

use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;

/// The provider.
pub struct LiveAccount;

const STATUS: MethodDef = def(
    m::LIVE_STATUS,
    "Whether ick is signed in to Live, as which gamertag, on which server and whether the account is a Live admin; the sign-in key is never shown",
    "{}",
    r#"{"signed_in":"boolean","gamertag?":"string","xuid?":"string","server?":"string","admin":"boolean (one of Live's admins: the Live menu's Playlists... and playlist.*)","busy":"boolean"}"#,
    "{}",
);

const SIGN_IN: MethodDef = def(
    m::LIVE_SIGN_IN,
    "Sign in to Live with a gamertag and its current sign-in code (the dashboard's sign-in): this machine becomes a device of the account and keeps its key in the macOS Keychain, never in a file or a log. REFUSED with the reason (a wrong code, no such gamertag, Live unreachable)",
    r#"{"gamertag":"string","code":"string (6 digits, 123456 or 123-456)","server?":"string (default the h2 Live service)"}"#,
    r#"{"signed_in":"boolean","gamertag":"string","xuid":"string","server":"string","admin":"boolean","busy":"boolean"}"#,
    r#"{"gamertag":"Maker","code":"123456"}"#,
);

const SIGN_OUT: MethodDef = def(
    m::LIVE_SIGN_OUT,
    "Sign out of Live: the key is removed from the Keychain. Signing out when signed out is not an error",
    "{}",
    r#"{"signed_in":"boolean","busy":"boolean"}"#,
    "{}",
);

const UPLOAD: MethodDef = def(
    m::FORGE_UPLOAD,
    "Upload the open Forge map variant to the signed-in Live account's list (the window's Upload to Live): the document in its play form, and the PNG at `preview` (at most 512 KB) when given. The document must be a map variant of at most 1 MiB. REFUSED with one line when signed out, over a limit, or refused by Live's checks and moderation. Publishing the same document twice answers `created: false`",
    r#"{"preview?":"string (a PNG file, at most 512 KB)"}"#,
    r#"{"id":"string","name":"string","created":"boolean","gamertag":"string|null","document_url":"string"}"#,
    "{}",
);

fn refused(e: String) -> agent_proto::RpcError {
    err(code::REFUSED, e)
}

fn sign_in(app: &mut App, p: &P) -> Reply {
    let gamertag = p.str("gamertag")?.to_owned();
    let code = p.str("code")?.to_owned();
    let server = p
        .opt_str("server")?
        .map_or_else(|| live_proto::DEFAULT_SERVER.to_owned(), str::to_owned);
    app.live_account.sign_in(&gamertag, &code, &server).map_err(refused)?;
    Ok(app.live_status())
}

fn sign_out(app: &mut App) -> Reply {
    app.live_account.sign_out().map_err(refused)?;
    Ok(json!({"signed_in": false, "busy": app.live_status()["busy"]}))
}

impl Provider for LiveAccount {
    fn methods(&self) -> Vec<MethodDef> {
        vec![STATUS, SIGN_IN, SIGN_OUT, UPLOAD]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        let p = P(params);
        match method {
            m::LIVE_STATUS => Some(Ok(app.live_status())),
            m::LIVE_SIGN_IN => Some(sign_in(app, &p)),
            m::LIVE_SIGN_OUT => Some(sign_out(app)),
            m::FORGE_UPLOAD => Some(
                p.opt_str("preview")
                    .and_then(|preview| app.forge_upload_now(preview).map_err(refused)),
            ),
            _ => None,
        }
    }
}
