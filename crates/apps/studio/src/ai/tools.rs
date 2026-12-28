//! Studio's agent API as chat tools: each method of `api.methods()` (name,
//! summary, params shape, result shape, example) becomes one function tool
//! whose arguments are the method's params. A tool call goes back through
//! [`parse_call`] to the method and its params, which the chat runs through
//! the same command layer as the UI.

use serde_json::{Map, Value, json};

use super::AiError;
use super::chat::{ToolCall, ToolDef};
use crate::api::MethodDef;

/// The longest tool description sent, in characters.
pub const MAX_DESCRIPTION: usize = 1000;

/// The tool name of a method: dots are not allowed in function names, so
/// `image.generate` is `image__generate`.
pub fn tool_name(method: &str) -> String {
    method.replace('.', "__")
}

/// The method of a tool name.
pub fn method_name(tool: &str) -> String {
    tool.replace("__", ".")
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

/// The JSON Schema of one value of a shape: a type word, a nested object
/// or free text.
fn value_schema(v: &Value) -> Value {
    match v {
        Value::String(s) => {
            let t = s.trim();
            let word = t.split(|c: char| !c.is_ascii_alphabetic()).next().unwrap_or("");
            let bare = word.len() == t.len();
            let mut schema = match word {
                "string" => json!({"type": "string"}),
                "integer" => json!({"type": "integer"}),
                "number" => json!({"type": "number"}),
                "boolean" => json!({"type": "boolean"}),
                _ if t.starts_with('[') => json!({"type": "array"}),
                _ => json!({}),
            };
            // A bare type word says it all; anything else keeps its text.
            let typed = matches!(word, "string" | "integer" | "number" | "boolean");
            if !(bare && typed) {
                schema["description"] = json!(cut(t, 200));
            }
            schema
        }
        Value::Object(_) => object_schema(v, false),
        Value::Array(_) => json!({"type": "array"}),
        _ => json!({}),
    }
}

/// The schema of an object shape (`"key?"` marks an optional field).
fn object_schema(shape: &Value, strict: bool) -> Value {
    let Some(o) = shape.as_object() else {
        return json!({"type": "object"});
    };
    let mut props = Map::new();
    let mut required = Vec::new();
    for (k, v) in o {
        let (name, req) = match k.strip_suffix('?') {
            Some(n) => (n, false),
            None => (k.as_str(), true),
        };
        props.insert(name.to_owned(), value_schema(v));
        if req {
            required.push(Value::String(name.to_owned()));
        }
    }
    let mut schema = json!({"type": "object", "properties": props});
    if !required.is_empty() {
        schema["required"] = Value::Array(required);
    }
    if strict {
        schema["additionalProperties"] = json!(false);
    }
    schema
}

/// The JSON Schema of a method's params shape (the `params` text of a
/// [`MethodDef`]).
pub fn schema_from_shape(shape: &str) -> Value {
    match serde_json::from_str::<Value>(shape) {
        Ok(v @ Value::Object(_)) => object_schema(&v, true),
        _ => json!({"type": "object"}),
    }
}

/// A tool for one method.
pub fn tool_for(d: &MethodDef) -> ToolDef {
    let mut description = d.summary.to_owned();
    if !d.result.is_empty() && d.result != "{}" {
        description.push_str(" Returns: ");
        description.push_str(d.result);
    }
    if d.example != "null" && !d.example.is_empty() {
        description.push_str(" Example: ");
        description.push_str(d.example);
    }
    ToolDef {
        name: tool_name(d.name),
        description: cut(&description, MAX_DESCRIPTION),
        parameters: schema_from_shape(d.params),
    }
}

/// A tool for every built method `keep` accepts. Planned methods have none.
pub fn tools(methods: &[MethodDef], keep: &dyn Fn(&str) -> bool) -> Vec<ToolDef> {
    methods
        .iter()
        .filter(|d| d.planned.is_none() && keep(d.name))
        .map(tool_for)
        .collect()
}

/// The most tools one chat request carries (OpenAI's limit).
pub const MAX_TOOLS: usize = 128;

/// The methods of the chat's everyday flows (`api/chat.rs`'s system
/// prompt says how to use them), first in every request whatever the
/// scope: where the owner looks, finding and placing content, the time of
/// day and the clouds, the checks and pictures of a review.
pub const FLOWS: &[&str] = &[
    "view.aim", "tag.search", "place.scatter", "tag.read", "scenario.list", "scenario.get", "scenario.select",
    "view.camera", "view.snapshot", "env.get", "env.set", "clouds.params", "clouds.set",
    "check.run", "playtest.static", "doc.undo", "session.methods",
];

/// The owner's verdicts (the skills' owner-only steps): never a chat tool.
/// The chat stages the work, puts it up with `review.add` and stops; the
/// owner accepts, keys, settles, resolves or approves in the window.
pub const OWNER_ONLY: &[&str] = &[
    "plan.accept", "look.accept", "concept.settle", "review.resolve", "image.accept", "image.apply",
    "package.enable", "package.export", "package.share", "package.share.words", "playlist.live.publish",
    "playlist.live.restore",
    "asset.new.keep", "codex.sign_in", "codex.sign_out",
];

/// Methods every chat has first, whatever the scope.
const CORE: &[&str] = &[
    "session", "shell", "doc", "source", "command", "check", "problems", "review", "edits",
    "studio", "tool", "view", "pair", "game", "preview", "job",
];

/// The namespaces a scope's work is in, most likely first.
fn scope_first(scope: &str) -> &'static [&'static str] {
    match scope {
        "project" => &["project", "map", "package", "workspace", "asset", "disc", "ai", "codex"],
        // The skills' block-out, art bible, concepts and look first
        // (`ai::guide`), then the level's own editing.
        "level" => &[
            "map", "plan", "blockout", "reference", "concept", "look", "tag", "scenario", "volume", "bitmap",
            "image", "mesh", "model", "geometry", "markers", "collision", "area", "nav", "ground", "ui", "hud",
            "script", "cinematic", "playtest", "recording", "anim", "sound", "shader", "mirror", "forge",
            "stage", "ai",
        ],
        "engine" => &[
            "playlist", "rules", "ui", "hud", "sound", "voice", "anim", "model", "bitmap",
            "image", "script", "forge", "ai",
        ],
        "disc" => &["disc", "tag", "ui", "hud", "model", "bitmap", "image", "sound", "anim", "shader", "voice"],
        "package" => &["package", "asset", "ai", "codex", "image", "sound", "voice", "model", "bitmap"],
        _ => &[],
    }
}

/// The tools of one chat request: every built method but `chat.*` and
/// [`OWNER_ONLY`], the [`FLOWS`] first, then the core, then the namespaces of `scope`, then
/// the rest, at most [`MAX_TOOLS`]. A model that wants a method the cut
/// left out finds it with `session.methods`.
pub fn chat_tools(methods: &[MethodDef], scope: &str) -> Vec<ToolDef> {
    let first = scope_first(scope);
    let rank = |name: &str| {
        let space = name.split('.').next().unwrap_or(name);
        if let Some(i) = FLOWS.iter().position(|f| *f == name) {
            i
        } else if let Some(i) = CORE.iter().position(|c| *c == space) {
            FLOWS.len() + i
        } else if let Some(i) = first.iter().position(|c| *c == space) {
            FLOWS.len() + CORE.len() + i
        } else {
            FLOWS.len() + CORE.len() + first.len()
        }
    };
    let mut kept: Vec<&MethodDef> = methods
        .iter()
        .filter(|d| d.planned.is_none() && !d.name.starts_with("chat.") && !OWNER_ONLY.contains(&d.name))
        .collect();
    kept.sort_by_key(|d| rank(d.name));
    kept.truncate(MAX_TOOLS);
    kept.into_iter().map(tool_for).collect()
}

/// The method and params a tool call asks for. The arguments are the JSON
/// text the model wrote: empty means no params, anything but an object is
/// refused.
pub fn parse_call(call: &ToolCall) -> Result<(String, Value), AiError> {
    let text = call.arguments.trim();
    let params = if text.is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str::<Value>(text).map_err(|e| {
            AiError::BadRequest(format!("{}: the arguments are not JSON: {e}", call.name))
        })?
    };
    if !params.is_object() {
        return Err(AiError::BadRequest(format!(
            "{}: the arguments are an object, not {params}",
            call.name
        )));
    }
    Ok((method_name(&call.name), params))
}
