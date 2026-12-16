//! `h2 rules publish|unpublish`: put a game type script on a Live server,
//! or take one down, as a local account (docs/formats/rules/rules-engine.md
//! "Publish it to Live", docs/live/live-server/api/live-api-rules.md
//! "Game types").
//!
//! The other `h2 rules` commands are pure and run in `h2-tools`; these two
//! sign with the accounts file, so they run in `h2` beside `h2 live maps
//! publish` (crates/apps/cli/src/tools.rs `forwards`). `publish FILE`
//! compiles the script with the files beside it that it `use`s, as
//! `h2 rules build` does, refuses one that does not check, and posts the
//! source and exactly those modules to `POST /v1/game-types` with a
//! `content.write` token from the account's key. `unpublish HASH` is
//! `DELETE /v1/game-types/{hash}`.
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use cli_help::Help;
use live_proto::lxm;
use live_proto::rules::{Script, Visibility, valid_hash};
use live_proto::sign::issue_token;
use serde::Deserialize;

use crate::live_accounts::{self, LocalAccount};
use crate::live_cmd::{Args, Client, HttpStatus, accounts_path, call_status, now, pick_account};

pub(crate) static HELP: Help = Help {
    name: "h2 rules publish",
    usage: &[
        "h2 rules publish FILE.rules [--unlisted] [--server URL] [--as GAMERTAG]",
        "h2 rules unpublish HASH [--server URL] [--as GAMERTAG]",
    ],
    summary: "Publish a game type script, with its modules and presets, to a Live server as a local account, or take it down.",
    commands: &[
        ("publish FILE", "check the script and publish it with the files it `use`s and its presets"),
        ("unpublish HASH", "take a game type you published down, its presets with it"),
    ],
    options: &[
        ("--unlisted", "publish: readable by hash, listed only to you (default: public)"),
        ("--server <URL>", "the Live server (default: $H2_LIVE_SERVER, then http://127.0.0.1:8074)"),
        ("--as <GAMERTAG>", "the local account to act as (needed when several are on the server)"),
    ],
    sections: &[],
    examples: &[
        "h2 rules publish slayer.rules --as Alpha",
        "h2 rules publish test.rules --unlisted --server http://127.0.0.1:8074",
        "h2 rules unpublish 3f2a...e1 --as Alpha",
    ],
    see: &[
        "docs/formats/rules/rules-engine.md",
        "docs/live/live-server/api/live-api-rules.md",
    ],
};

/// Why a publish or an unpublish did not happen.
#[derive(Debug)]
pub enum RulesPublishError {
    /// The script does not compile, verify or fit: the check's lines.
    Check(String),
    /// No local account to sign with on this server (or several, and no
    /// `--as`).
    NoAccount(String),
    /// The server answered with an error status.
    Refused { status: u16, message: String },
}

impl fmt::Display for RulesPublishError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Check(lines) => write!(f, "the script does not check:\n{}", lines.trim_end()),
            Self::NoAccount(why) => write!(f, "no account to publish as: {why}"),
            Self::Refused { status, message } => {
                write!(f, "the server refused it (HTTP {status}): {message}")
            }
        }
    }
}

impl std::error::Error for RulesPublishError {}

/// What a publish did to the server's copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// A game type the server did not have (201).
    New,
    /// Its author's game type again with other presets, modules or
    /// visibility (200, saved).
    Updated,
    /// The same as the server's copy: nothing written.
    Unchanged,
}

/// A publish's answer.
#[derive(Debug, Clone)]
pub struct Published {
    pub hash: String,
    pub name: String,
    pub presets: Vec<String>,
    pub visibility: Visibility,
    /// The module names sent beside the source.
    pub modules: Vec<String>,
    pub change: Change,
}

pub fn run(words: Vec<String>) -> Result<()> {
    let mut args = Args(words);
    match args.0.first().map(String::as_str) {
        Some("publish") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let unlisted = args.flag("--unlisted");
            let [file] = args
                .positional_for(&HELP)?
                .try_into()
                .map_err(|_| HELP.error("publish takes one FILE.rules"))?;
            let visibility = if unlisted { Visibility::Unlisted } else { Visibility::Public };
            let client = Client::connect(server)?;
            let p = publish(&client, &accounts_path()?, as_tag.as_deref(), Path::new(&file), visibility)?;
            print!("{}", published_text(&p, &client.base));
            Ok(())
        }
        Some("unpublish") => {
            args = args.shift();
            let server = args.take("--server")?;
            let as_tag = args.take("--as")?;
            let [hash] = args
                .positional_for(&HELP)?
                .try_into()
                .map_err(|_| HELP.error("unpublish takes one HASH"))?;
            let client = Client::connect(server)?;
            unpublish(&client, &accounts_path()?, as_tag.as_deref(), &hash)?;
            println!("unpublished {hash} from {}", client.base);
            Ok(())
        }
        Some("-h" | "--help") => HELP.exit(),
        _ => Err(HELP.error("expected publish or unpublish")),
    }
}

/// What `publish` prints.
pub fn published_text(p: &Published, server: &str) -> String {
    let change = match p.change {
        Change::New => "new",
        Change::Updated => "updated",
        Change::Unchanged => "unchanged: the server already had it as it is",
    };
    let visibility = match p.visibility {
        Visibility::Public => "public",
        Visibility::Unlisted => "unlisted",
    };
    let presets = if p.presets.is_empty() {
        "none".to_string()
    } else {
        p.presets.join(", ")
    };
    let mut s = format!("published {}  \"{}\"  on {server} ({visibility}, {change})\n", p.hash, p.name);
    s.push_str(&format!("presets: {presets}\n"));
    if !p.modules.is_empty() {
        s.push_str(&format!("modules: {}\n", p.modules.join(", ")));
    }
    s
}

/// The script at `file` and the files it `use`s (beside it, as
/// `h2 rules build` reads them), by the name each `use` gives, once it
/// compiles, verifies and fits.
pub fn gather(file: &Path) -> Result<(String, BTreeMap<String, String>)> {
    let source = std::fs::read_to_string(file)
        .map_err(|e| anyhow::anyhow!("reading {}: {e}", file.display()))?;
    let label = file.display().to_string();
    let root = file
        .file_name()
        .map_or_else(|| label.clone(), |n| n.to_string_lossy().into_owned());
    let read: RefCell<BTreeMap<String, String>> = RefCell::default();
    let reader = |name: &str| -> Option<String> {
        if let Some(text) = read.borrow().get(name) {
            return Some(text.clone());
        }
        let text = read_capped(&module_path(file, name))?;
        read.borrow_mut().insert(name.to_string(), text.clone());
        Some(text)
    };
    let compiled = rules::lang::diagnose_files(&root, &source, &reader);
    if compiled.ir.is_none() {
        let mut lines = String::new();
        for d in compiled.errors() {
            let at = d
                .file
                .as_deref()
                .map_or_else(|| label.clone(), |f| module_path(file, f).display().to_string());
            lines.push_str(&format!("{at}:{}:{}: {} [{}]\n", d.pos.line, d.pos.col, d.message, d.code));
        }
        return Err(RulesPublishError::Check(lines).into());
    }
    rules::ship_files(&root, &source, &reader)
        .map_err(|e| RulesPublishError::Check(format!("{label}: refused: {e}\n")))?;
    let modules = read.into_inner();
    Ok((source, modules))
}

/// A module's text, read to one byte past the source cap so the compile
/// reports its size.
fn read_capped(path: &Path) -> Option<String> {
    use std::io::Read as _;
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(rules::lang::MAX_SOURCE_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// The path of module `name` of the script at `file`.
fn module_path(file: &Path, name: &str) -> PathBuf {
    file.with_file_name(name)
}

/// The account to sign as, and its author id on `client`'s server.
fn signer(client: &Client, accounts: &Path, as_tag: Option<&str>) -> Result<(LocalAccount, String)> {
    let me = pick_account(client, accounts, as_tag)
        .map_err(|e| RulesPublishError::NoAccount(format!("{e:#}")))?;
    let author = me
        .id
        .clone()
        .unwrap_or_else(|| live_accounts::author_id(me.xuid, &client.discovery.id));
    Ok((me, author))
}

/// A server error as [`RulesPublishError::Refused`]; any other error as it is.
fn refused(e: anyhow::Error) -> anyhow::Error {
    match e.chain().find_map(|c| c.downcast_ref::<HttpStatus>()) {
        Some(h) => RulesPublishError::Refused { status: h.code, message: h.detail.clone() }.into(),
        None => e,
    }
}

#[derive(Deserialize)]
struct SaveAnswer {
    saved: bool,
    script: Script,
}

/// Checks `file`, then publishes it with its modules and presets as the
/// local account `as_tag` (or the only one on the server).
pub fn publish(
    client: &Client,
    accounts: &Path,
    as_tag: Option<&str>,
    file: &Path,
    visibility: Visibility,
) -> Result<Published> {
    let (source, modules) = gather(file)?;
    let (me, author) = signer(client, accounts, as_tag)?;
    let token = issue_token(&me.key_pair()?, &author, &client.discovery.id, lxm::CONTENT_WRITE, now());
    let body = serde_json::json!({
        "source": source,
        "modules": modules,
        "visibility": visibility,
    });
    let req = client
        .agent
        .post(&client.url("/game-types"))
        .set("content-type", "application/json");
    let req = client.authorized(req, token)?;
    let (status, text) = call_status(req, Some(body.to_string().as_bytes())).map_err(refused)?;
    let answer: SaveAnswer = serde_json::from_str(&text)
        .map_err(|e| anyhow::anyhow!("POST /v1/game-types: an unexpected reply: {e}"))?;
    let change = match (status, answer.saved) {
        (201, _) => Change::New,
        (_, true) => Change::Updated,
        (_, false) => Change::Unchanged,
    };
    let s = answer.script.summary;
    Ok(Published {
        hash: s.hash,
        name: s.name,
        presets: s.presets,
        visibility: s.visibility,
        modules: modules.into_keys().collect(),
        change,
    })
}

/// Takes the game type `hash` down as the local account.
pub fn unpublish(client: &Client, accounts: &Path, as_tag: Option<&str>, hash: &str) -> Result<()> {
    if !valid_hash(hash) {
        return Err(HELP.error(format!("{hash:?} is not a game type hash (64 lowercase hex digits)")));
    }
    let (me, author) = signer(client, accounts, as_tag)?;
    let token = issue_token(&me.key_pair()?, &author, &client.discovery.id, lxm::CONTENT_WRITE, now());
    let req = client.agent.delete(&client.url(&format!("/game-types/{hash}")));
    let req = client.authorized(req, token)?;
    call_status(req, None).map_err(refused)?;
    Ok(())
}

#[cfg(test)]
#[path = "live_rules_tests.rs"]
mod tests;

#[cfg(test)]
mod help_tests {
    #[test]
    fn rules_publish_help_documents_every_flag() {
        cli_help::assert_help_documented!([super::HELP], &[]);
    }
}
