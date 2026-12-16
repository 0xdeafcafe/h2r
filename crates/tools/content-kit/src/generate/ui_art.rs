//! Queue the art in content/ui/art/generate.yaml for review in Studio.
//!
//! ```text
//! content-gen ui-art            # every job that has no art yet
//! content-gen ui-art --dry-run  # print the jobs, call nothing
//! content-gen ui-art icon-video # only these ids
//! ```
//!
//! Calls `h2 studio image.generate` with `review:` set; the owner's Accept in
//! Studio's Review panel writes the slot (docs/extensions/game/adding-ui.md, "Art for a
//! new screen"). A job whose review is accepted or still open is skipped; one
//! with changes asked is regenerated with the owner's comment added.
//! Studio must run with H2_IMAGEGEN=codex and H2_IMAGEGEN_CODEX_MODEL=gpt-6.2-astra.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

const WANT: [(&str, &str); 2] = [
    ("H2_IMAGEGEN", "codex"),
    ("H2_IMAGEGEN_CODEX_MODEL", "gpt-6.2-astra"),
];

fn manifest_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui/art/generate.yaml")
}

fn studio(method: &str, params: Option<&Value>) -> Result<Value> {
    studio_answer(method, params)?.map_err(|msg| anyhow::anyhow!("ui-art-generate: `h2 studio {method}` failed: {msg}"))
}

/// A call's answer, or the error the CLI prints for a refused call, so a
/// caller can take a refusal it expects (an idle check's "no image").
fn studio_answer(method: &str, params: Option<&Value>) -> Result<Result<Value, String>> {
    let mut cmd = Command::new("h2");
    cmd.arg("studio").arg(method);
    if let Some(p) = params {
        cmd.arg(p.to_string());
    }
    let r = cmd.output().with_context(|| format!("running `h2 studio {method}`"))?;
    let stdout = String::from_utf8_lossy(&r.stdout).into_owned();
    if !r.status.success() {
        let stderr = String::from_utf8_lossy(&r.stderr).into_owned();
        let msg = if stderr.is_empty() { stdout } else { stderr };
        return Ok(Err(msg.trim().to_owned()));
    }
    if stdout.trim().is_empty() {
        Ok(Ok(json!({})))
    } else {
        Ok(Ok(serde_json::from_str(&stdout)?))
    }
}

fn str_of<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn finish(job: &Value) -> Result<Value> {
    // Studio makes one picture at a time: wait for this one before the next.
    loop {
        let r = studio("image.result", Some(&json!({ "id": job })))?;
        if str_of(&r, "state") != "running" {
            return Ok(r);
        }
        std::thread::sleep(Duration::from_secs(5));
    }
}

fn wait_idle() -> Result<()> {
    // A job already running (an earlier run's, or the owner's) goes first.
    // A Studio that has made no picture yet answers that there is none,
    // which is idle too (a fresh data folder's first run).
    let r = match studio_answer("image.result", None)? {
        Ok(r) => r,
        Err(msg) if msg.contains("no image has been generated") => return Ok(()),
        Err(msg) => bail!("ui-art-generate: `h2 studio image.result` failed: {msg}"),
    };
    if str_of(&r, "state") == "running" {
        finish(&r["id"])?;
    }
    Ok(())
}

fn check_studio() -> Result<()> {
    // No Studio method reports its image source or model, so this checks
    // the environment this shell passes on (Studio is started from it) and
    // that the socket answers. The first answer's `generator` is checked too.
    let bad: Vec<String> = WANT
        .iter()
        .filter(|(k, v)| std::env::var(k).ok().as_deref() != Some(*v))
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    if !bad.is_empty() {
        bail!(
            "ui-art-generate: set {} on the Studio process (docs/runtime/switches.md), \
             restart Studio, and run this from the same environment",
            bad.join(" and ")
        );
    }
    let methods = studio("session.methods", None)?;
    if !methods.to_string().contains("image.generate") {
        bail!("ui-art-generate: Studio does not offer image.generate");
    }
    Ok(())
}

/// `json.dumps` as Python writes it (", " and ": " separators, ASCII only),
/// so the dry-run lines read as they always have.
fn py_dumps(v: &Value, out: &mut String) {
    match v {
        Value::String(s) => {
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c if (' '..='~').contains(&c) => out.push(c),
                    c => {
                        let mut buf = [0u16; 2];
                        for u in c.encode_utf16(&mut buf) {
                            out.push_str(&format!("\\u{u:04x}"));
                        }
                    }
                }
            }
            out.push('"');
        }
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                py_dumps(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                py_dumps(&Value::String(k.clone()), out);
                out.push_str(": ");
                py_dumps(x, out);
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// How Python's `{x!r}` shows a string (single quotes unless it holds one).
fn py_repr(s: &str) -> String {
    if s.contains('\'') && !s.contains('"') {
        format!("\"{s}\"")
    } else {
        format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
    }
}

pub fn run(args: &[String]) -> Result<bool> {
    let argv: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let dry = args.iter().any(|a| a == "--dry-run");
    let path = manifest_path();
    let text = std::fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))?;
    let man: Value = serde_yaml_ng::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;

    let empty = Vec::new();
    let all_jobs = man["jobs"].as_array().unwrap_or(&empty);
    let jobs: Vec<&Value> = all_jobs
        .iter()
        .filter(|j| argv.is_empty() || argv.iter().any(|a| a.as_str() == str_of(j, "id")))
        .collect();
    if !dry {
        check_studio()?;
    }
    let mut reviews: Map<String, Value> = Map::new();
    if !dry {
        let list = studio("review.list", None)?;
        if let Some(items) = list.get("items").and_then(Value::as_array) {
            for i in items {
                reviews.insert(str_of(i, "title").to_string(), i.clone());
            }
        }
    }
    let mut queued = 0;
    for j in jobs {
        let id = str_of(j, "id");
        let title = format!("{id}: {}", str_of(j, "title"));
        if let Some(b) = j.get("blocked").filter(|b| !b.is_null() && b.as_str() != Some("")) {
            println!("skip {id}: blocked, {}", b.as_str().map(str::to_string).unwrap_or_else(|| b.to_string()));
            continue;
        }
        let old = reviews.get(&title);
        let mut style = man["style"].as_str().unwrap_or("").to_string();
        if let Some(name) = j.get("style").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            match man.get("styles").and_then(|s| s.get(name)).and_then(Value::as_str) {
                Some(s) if !s.is_empty() => style = s.to_string(),
                _ => bail!(
                    "ui-art-generate: job {id} names style {}, which is not in styles: in {}",
                    py_repr(name),
                    path.display()
                ),
            }
        }
        let mut prompt = format!("{} {style}", str_of(j, "prompt"));
        if let Some(o) = old {
            let state = str_of(o, "state");
            if state == "accepted" || state == "pending" {
                println!("skip {id}: review is {state}");
                continue;
            }
            if state == "changes_asked" {
                prompt.push_str(&format!(" Owner feedback: {}", str_of(o, "comment")));
            }
        }
        let mut params = json!({
            "prompt": prompt,
            "references": j.get("references").cloned().unwrap_or_else(|| json!([])),
            "bitmap": j.get("bitmap").cloned().unwrap_or(Value::Null),
            "image": j.get("image").cloned().unwrap_or_else(|| json!(0)),
            "review": { "title": title, "note": j["review"].get("note").cloned().unwrap_or_else(|| json!("")) },
        });
        if j.get("image").and_then(Value::as_str) == Some("new") {
            params["like"] = j.get("like").cloned().unwrap_or_else(|| json!(0));
            if let Some(size) = j.get("size") {
                params["size"] = size.clone();
            }
        }
        if dry {
            let mut s = String::new();
            py_dumps(&params, &mut s);
            let cut: String = s.chars().take(160).collect();
            println!("would run {id}: {cut}");
            continue;
        }
        wait_idle()?;
        let r = studio("image.generate", Some(&params))?;
        if r.get("generator").and_then(Value::as_str) != Some("codex") {
            let g = match r.get("generator") {
                Some(Value::String(s)) => py_repr(s),
                Some(Value::Null) | None => "None".to_string(),
                Some(v) => v.to_string(),
            };
            bail!(
                "ui-art-generate: Studio generates with {g}, not codex; \
                 job {id} was started, discard it in the Review panel"
            );
        }
        queued += 1;
        let done = finish(&r["id"])?;
        let show = |v: Option<&Value>| match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => "None".to_string(),
            Some(v) => v.to_string(),
        };
        println!(
            "{}",
            format!(
                "queued {id}: job {}, review {}, {} {}",
                show(r.get("id")),
                show(r.get("review")),
                show(done.get("state")),
                str_of(&done, "error")
            )
            .trim_end()
        );
    }
    if let Some(comp) = man.get("composites").and_then(Value::as_object).filter(|c| !c.is_empty()) {
        let n = comp.get("skulls").and_then(Value::as_object).map_or(0, |s| s.len());
        println!(
            "{n} skull composites are listed, not run: they are a package build step \
             (docs/extensions/game/adding-ui.md)"
        );
    }
    println!("{queued} queued");
    Ok(true)
}
