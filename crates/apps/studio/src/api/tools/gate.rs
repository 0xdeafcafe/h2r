//! What an assistant may not do by itself (docs/apps/studio/agent-api/studio-tools.md,
//! "The owner's gates"): verdicts, publishing, paid making, saving over a
//! file and deleting. Studio checks every call an assistant makes, however
//! it comes: through a tool, through the assistant's socket, or from inside
//! another method (`command.run`). No param gets past it, and the answer
//! says which button is the owner's.

use std::path::Path;

use agent_proto::{Request, Response, RpcError};
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::super::{Api, Reply, err, scope};
use crate::app::{App, Doc, SaveTarget, package_journal};

/// Why a call is the owner's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Why {
    /// It says yes to a piece of work.
    Verdict,
    /// Others can have it from then on, or an account changes.
    Publishing,
    /// It may cost money or use up what the owner has paid for.
    Paid,
    /// It writes over a file that is there.
    SavingOver,
    /// Something of the owner's is gone and Undo does not bring it back.
    Deleting,
    /// It takes the window away from the owner.
    Window,
}

impl Why {
    pub(crate) fn word(self) -> &'static str {
        match self {
            Why::Verdict => "verdict",
            Why::Publishing => "publishing",
            Why::Paid => "paid",
            Why::SavingOver => "saving_over",
            Why::Deleting => "deleting",
            Why::Window => "window",
        }
    }

    /// The words of the button that does it for the owner.
    pub(crate) fn button(self) -> &'static str {
        match self {
            Why::Verdict => "Accept it",
            Why::Publishing => "Publish it",
            Why::Paid => "Make it",
            Why::SavingOver => "Save over it",
            Why::Deleting => "Delete it",
            Why::Window => "Do it",
        }
    }

    fn says(self) -> &'static str {
        match self {
            Why::Verdict => "is the owner's to decide",
            Why::Publishing => "gives something to other people, or changes an account: that is the owner's",
            Why::Paid => "may cost money: that is the owner's to start",
            Why::SavingOver => "writes over a file that is there: that is the owner's",
            Why::Deleting => "deletes something Undo does not bring back: that is the owner's",
            Why::Window => "takes the window away from the owner",
        }
    }
}

/// The methods that are always the owner's, past the verdicts of
/// [`scope::OWNER_ONLY`], and where the owner does it.
pub(crate) const GATED: &[(&str, Why, &str)] = &[
    ("ai.accept", Why::Verdict, "Accept it where it was made"),
    (m::COPY_TAKE, Why::Verdict, "choose on it in History"),
    ("forge.upload", Why::Publishing, "upload it from the Forge page"),
    ("map.share", Why::Publishing, "File > Share map"),
    ("live.sign_in", Why::Publishing, "Tools > Live account"),
    ("live.sign_out", Why::Publishing, "Tools > Live account"),
    ("ai.generate", Why::Paid, "press Make on the page it is for"),
    ("ai.budget.set", Why::Paid, "Settings > Assistant, OpenAI, most a month"),
    ("asset.new", Why::Paid, "File > New picture"),
    ("asset.pictures", Why::Paid, "press Make on the asset's Concept page"),
    ("asset.sheet", Why::Paid, "press Make the sheet on the asset's Concept page"),
    ("codex.test", Why::Paid, "File > Codex: Test"),
    ("image.generate", Why::Paid, "open the picture and press Make"),
    ("image.edit", Why::Paid, "open the picture and press Make"),
    ("image.variations", Why::Paid, "open the picture and press Make"),
    ("concept.generate", Why::Paid, "press Make on the concept board"),
    (m::JOIN_MAKE, Why::Paid, "press Make in the Join window"),
    ("make.like", Why::Paid, "File > New picture like another"),
    ("voice.say", Why::Paid, "open the voice and press Say"),
    ("voice.newline.generate", Why::Paid, "open the voice's new line and press Make"),
    ("voice.newline.say_all", Why::Paid, "open the voice and press Say all"),
    ("voice.newline.batch", Why::Paid, "open the voice and press Say all"),
    ("vr.save", Why::SavingOver, "press Save on the VR page"),
    ("games.delete", Why::Deleting, "delete it in Games"),
    ("profiler.delete", Why::Deleting, "delete it on the Profiler page"),
    ("vr.delete", Why::Deleting, "delete it on the VR page"),
    ("vr.discard", Why::Deleting, "press Put back on the VR page"),
    ("films.clips.delete", Why::Deleting, "delete it on the Captures page"),
    ("pose.preset.delete", Why::Deleting, "delete it on the Pose page"),
    ("voice.made.remove", Why::Deleting, "delete it on the voice's Lines"),
    ("voice.newline.discard", Why::Deleting, "drop it on the voice's page"),
    ("history.restore", Why::Deleting, "put it back on the History page"),
    ("strings.draft.discard", Why::Deleting, "drop it on the Strings page; Undo takes your own change back (history)"),
    ("studio.restart", Why::Window, "restart from the status bar"),
];

/// The params that say what would be lost is not wanted.
const OVER: [&str; 2] = ["replace", "replace_map_variants"];

/// Whether `method` writes a file where its `path` says. Every method's
/// `out`, `dest` and `render` are such files.
fn writes_at_path(method: &str) -> bool {
    matches!(method.rsplit('.').next(), Some("save" | "save_as" | "export"))
}

/// The file that is there and `method` would write over. Studio's own
/// pictures in its cache are nobody's work.
fn written_over<'a>(method: &str, params: &'a Value) -> Option<&'a str> {
    let mut keys = vec!["out", "dest", "render"];
    if writes_at_path(method) {
        keys.extend(["path", "file"]);
    }
    let ours = |path: &Path| {
        let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
        let path = real(path);
        path.starts_with(real(&studio_proto::output_dir()))
    };
    keys.into_iter().filter_map(|key| params.get(key)?.as_str()).find(|path| {
        let path = Path::new(path);
        path.exists() && !path.is_dir() && !ours(path)
    })
}

/// Why `method` with `params` is not an assistant's to call, and what the
/// owner does in its place; `None` when it is.
pub(crate) fn owners(app: &App, method: &str, params: &Value) -> Option<(Why, String)> {
    // A new vehicle, weapon or skybox is a document: no picture is made with it.
    let made = method == "asset.new" && params["kind"].as_str().is_some_and(|k| crate::app::asset_docs::kind_of(k).is_some());
    if !made && let Some((_, why, owner)) = GATED.iter().find(|(name, ..)| *name == method) {
        return Some((*why, (*owner).to_owned()));
    }
    let on = |key: &str| params.get(key).and_then(Value::as_bool) == Some(true);
    if method == m::MAKE_PICTURE_START && app.make_picture_source() == "openai" {
        let protected = !on("words_only") && app.maker.ui.picture.as_ref().is_some_and(|draft| {
            draft.references.iter().any(|r| r.words_only && r.send_pixels)
        });
        if !protected {
            return Some((Why::Paid, "press Make in Studio".to_owned()));
        }
        // The Make handler gives protected pixels its own ai.disc_upload refusal.
    }
    if method == m::COPY_SETTING && params.get("works_in").is_some() {
        return Some((Why::Verdict, "turn it in Tools > Settings".to_owned()));
    }
    if method == m::WORKSPACE_PRUNE && !on("dry_run") {
        return Some((Why::Deleting, "press Clean up on the Workspace page".to_owned()));
    }
    // A question about unsaved edits is the owner's to answer.
    if on("discard") {
        return Some((Why::Deleting, "save or drop the unsaved edits in Studio, then ask again".to_owned()));
    }
    if let Some(key) = OVER.into_iter().find(|key| on(key)) {
        return Some((Why::SavingOver, format!("save it in Studio and answer yes there; or call this without {key}, under another name")));
    }
    // A screen, a HUD and a tag can go into the level.
    let map = || match params["doc"].as_str() {
        None => super::super::docs::front_save(app).is_none_or(|(doc, _)| matches!(doc, Doc::Ui | Doc::Hud | Doc::Tag(_))),
        Some(doc) => !matches!(doc, "rules" | "variant" | "playlists"),
    };
    if method == m::DOC_SAVE
        && map()
        && let SaveTarget::File(path) = app.save_target()
        && path.exists()
    {
        return Some((Why::SavingOver, host_shell::words::say("press Save in Studio (Cmd+S)").into_owned()));
    }
    written_over(method, params).map(|_| (Why::SavingOver, "name a file that is not there yet, or save it in Studio".to_owned()))
}

/// The refusal of a call that is the owner's.
pub(crate) fn owner_refusal(app: &App, method: &str, params: &Value) -> Option<RpcError> {
    let (why, owner) = owners(app, method, params)?;
    Some(refusal(method, params, why, &owner))
}

fn refusal(method: &str, params: &Value, why: Why, owner: &str) -> RpcError {
    let mut e = err(code::REFUSED, format!("{method} {}. The owner can: {owner}", why.says()));
    e.data = Some(json!({"scope": "owner", "why": why.word(), "button": why.button(), "owner": owner, "method": method, "params": params}));
    e
}

/// A menu's rows are its commands and not methods, so nothing says what one
/// would do.
fn window_row(method: &str, params: &Value) -> Option<RpcError> {
    (method == m::SHELL_MENU).then(|| {
        let mut e = refusal(method, params, Why::Window, "pick it in the menu bar");
        e.message = "shell.menu is the owner's menu bar: call the method itself (help finds it)".to_owned();
        e
    })
}

/// The refusal of a verdict, with what the owner does in its place.
fn verdict(mut e: RpcError, params: &Value) -> RpcError {
    if let Some(data) = e.data.as_mut()
        && data["why"] == "owner_only"
    {
        data["scope"] = json!("owner");
        data["why"] = json!(Why::Verdict.word());
        data["button"] = json!(Why::Verdict.button());
        data["owner"] = json!("decide it in the window; put the work up with review.add and stop");
        data["params"] = params.clone();
    }
    e
}

impl Api {
    /// One call as an assistant makes it: the owner's gates, the open Agent
    /// request's bounds (`app::agent_edit`), and the package journal's
    /// author. `conversation` is the assistant's in Studio; with none it is
    /// an outside agent.
    ///
    /// The tools' own methods are not bounded here: each call they make is.
    pub fn call_as_chat(&mut self, app: &mut App, method: &str, params: Value, conversation: Option<&str>) -> Reply {
        let by = if conversation.is_some() { "chat" } else { "agent" };
        let mut params = params;
        package_journal::as_by(by, || {
            if !method.starts_with("tools.") {
                return self.gated(app, method, params, true);
            }
            if let (Some(id), Some(given)) = (conversation, params.as_object_mut()) {
                given.insert("conversation".into(), json!(id));
            }
            self.call(app, method, params)
        })
    }

    /// [`Self::call_as_chat`] from inside a tool. A call that is only tried
    /// (`counts` false) is not put down to an open Agent request.
    pub(super) fn gated(&mut self, app: &mut App, method: &str, params: Value, counts: bool) -> Reply {
        let request = Request::new(0, method, params);
        if let Some(e) = scope::chat_call_refusal(&request) {
            return Err(verdict(e, &request.params));
        }
        if let Some(e) = window_row(method, &request.params) {
            return Err(e);
        }
        app.agent_gate(method, &request.params)?;
        let watch = if counts { app.agent_watch() } else { None };
        let was = std::mem::replace(&mut self.commands.chat, true);
        let r = self.call(app, method, request.params.clone());
        self.commands.chat = was;
        let Some(watch) = watch else { return r };
        let mut answer = Some(match r {
            Ok(v) => Response::ok(json!(0), v),
            Err(e) => Response::err(json!(0), e),
        });
        app.agent_attribute(watch, method, &request.params, &mut answer);
        let answer = answer.unwrap_or_else(|| Response::ok(json!(0), Value::Null));
        match answer.error {
            Some(e) => Err(e),
            None => Ok(answer.result.unwrap_or(Value::Null)),
        }
    }
}
