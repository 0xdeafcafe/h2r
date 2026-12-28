//! What the owner adds to the assistant: skills, and servers of tools (MCP)
//! (docs/apps/studio/assistant.md, "Skills" and "Servers of tools").
//!
//! Nothing here comes by itself. A skill is looked at first ([`Found`]) and
//! copied when the owner says yes; a server is written down with the command
//! it runs. Neither is ever looked for in a package.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};

use serde::{Deserialize, Serialize};
use tempfile::TempDir;

use crate::app::rush_run::{Invocation, path_env};
use crate::app::shell::{Doc, LinkPage, Page};
use crate::app::App;
use crate::app::patch_store::SCRATCH;

use super::connect::Machine;
use super::{Settings, ToolServer, serve};

/// The most that a skill holds, and how deep a folder is searched for one.
const FILES: usize = 500;
const BYTES: u64 = 20 << 20;
const DEEP: usize = 6;
/// The most skills one folder or link offers.
const SKILLS: usize = 60;
/// How much of what a skill says of itself goes along.
const ABOUT: usize = 400;

/// Where something is on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum On {
    #[default]
    Off,
    Everywhere,
    /// While one of these packages is the one being worked on.
    Packages(BTreeSet<String>),
}

/// What the owner picks for the package that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Off,
    Here,
    Everywhere,
}

impl On {
    pub fn state(&self, package: Option<&str>) -> Turn {
        match self {
            On::Everywhere => Turn::Everywhere,
            On::Packages(all) if package.is_some_and(|p| all.contains(p)) => Turn::Here,
            _ => Turn::Off,
        }
    }

    pub fn here(&self, package: Option<&str>) -> bool {
        self.state(package) != Turn::Off
    }

    /// How many other packages it is on in.
    pub fn elsewhere(&self, package: Option<&str>) -> usize {
        match self {
            On::Packages(all) => all.iter().filter(|p| Some(p.as_str()) != package).count(),
            _ => 0,
        }
    }

    pub fn turn(&mut self, to: Turn, package: Option<&str>) {
        *self = match (to, package, std::mem::take(self)) {
            (Turn::Everywhere, ..) => On::Everywhere,
            (Turn::Here, None, was) => was,
            (Turn::Here, Some(p), On::Packages(mut all)) => {
                all.insert(p.to_owned());
                On::Packages(all)
            }
            (Turn::Here, Some(p), _) => On::Packages([p.to_owned()].into()),
            (Turn::Off, Some(p), On::Packages(mut all)) => {
                all.remove(p);
                if all.is_empty() { On::Off } else { On::Packages(all) }
            }
            (Turn::Off, ..) => On::Off,
        };
    }
}

// ---------- skills ----------

/// A skill the owner added. Its files are a copy, in [`folder`].
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub name: String,
    pub about: String,
    /// The folder or the link it came from.
    pub from: String,
    pub on: On,
}

/// A skill that is not added yet: everything the owner is shown of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub about: String,
    folder: PathBuf,
    /// Its files, by their paths in it.
    pub files: Vec<String>,
    /// Those of them that are programs or scripts.
    pub runs: Vec<String>,
    /// The tools it says it uses.
    pub uses: String,
    /// What is in its folder and stays behind: links to elsewhere.
    pub left: Vec<String>,
}

/// Studio's own skill for an editor, which `read` answers.
pub struct Own {
    /// Its page in the library: `doc:skills/<id>`.
    pub id: &'static str,
    pub name: &'static str,
    pub about: &'static str,
}

pub const OWN: &[Own] = &[
    Own { id: "h2-studio-agent", name: "Working in ick", about: "How ick is driven, what it refuses, and which steps are yours" },
    Own { id: "h2-blockout", name: "Blocking out a level", about: "From a sketch to a level that can be walked" },
    Own { id: "h2-art-bible", name: "Looking like Halo 2", about: "What shapes, materials and pictures have to keep to" },
    Own { id: "h2-concepts-look", name: "Concepts and materials", about: "Concept pictures, and the look of a level's surfaces" },
    Own { id: "h2-studio-content", name: "Models, sounds and screens", about: "Making something, and trying it in the game" },
    Own { id: "h2-rules", name: "Game types", about: "Writing the rules of a game, and testing them" },
    Own { id: "h2-agent-api", name: "The running game", about: "Looking at a game that runs, and measuring it" },
];

/// The page of the guide and the own skills for the page in front.
fn fitting(app: &App) -> (&'static str, &'static [&'static str]) {
    const CONTENT: &[&str] = &["h2-studio-content"];
    const PICTURE: &[&str] = &["h2-art-bible"];
    const MATERIAL: &[&str] = &["h2-concepts-look", "h2-art-bible"];
    const MODEL: &[&str] = &["h2-studio-content", "h2-art-bible"];
    const RULES: &[&str] = &["h2-rules"];
    const GAME: &[&str] = &["h2-agent-api"];
    let tag = |id| match app.tags.tag(id).map(|t| tags::defs::fourcc_text(t.group)).as_deref() {
        Some("bitm") => ("picture", PICTURE),
        Some("shad" | "stem") => ("material", MATERIAL),
        Some("mode" | "hlmt" | "coll" | "phmo") => ("model", MODEL),
        Some("jmad") => ("rig", CONTENT),
        Some("snd!" | "lsnd") => ("sound", CONTENT),
        Some("effe" | "PRTM" | "prt3") => ("effect", CONTENT),
        Some("sbsp") => ("building", MODEL),
        _ => ("tags", CONTENT),
    };
    match app.front_page() {
        Page::World => ("level", &["h2-blockout", "h2-art-bible"]),
        Page::Cinematics => ("cinematic", CONTENT),
        Page::Link(LinkPage::ShortFilm) => ("short-film", CONTENT),
        Page::Sky => ("sky", CONTENT),
        Page::Doc(Doc::Tag(id)) => tag(id),
        Page::Tag | Page::Doc(Doc::SourceAsset(_)) => ("tags", CONTENT),
        Page::Doc(Doc::Material(_)) => ("material", MATERIAL),
        Page::Doc(Doc::Sound(_)) => ("sound", CONTENT),
        Page::Doc(Doc::Asset(_)) => ("asset", CONTENT),
        Page::Doc(Doc::Voice) => ("voice", CONTENT),
        Page::Doc(Doc::Rules | Doc::GameContent) => ("game-types", RULES),
        Page::Doc(Doc::Hud | Doc::Ui) => ("hud", CONTENT),
        Page::Doc(Doc::Package) => ("packages", &[]),
        Page::Link(LinkPage::NewPicture | LinkPage::Make) => ("picture", PICTURE),
        Page::Link(LinkPage::Session | LinkPage::Rendering | LinkPage::Objects | LinkPage::Profiler) => ("playing", GAME),
        _ => ("", &[]),
    }
}

/// Where the skills are kept.
pub fn folder(root: &Path) -> PathBuf {
    root.join("studio").join("assistant").join("skills")
}

/// `name` as a folder's and a skill's name.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().chars().take(64) {
        match c.to_ascii_lowercase() {
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if out.ends_with('-') || out.is_empty() => {}
            _ => out.push('-'),
        }
    }
    out.trim_end_matches('-').to_owned()
}

/// `text` on one line, cut where it goes on for long.
fn line(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(ABOUT) {
        Some((at, _)) => format!("{}...", &line[..at]),
        None => line,
    }
}

/// Every skill in `root`: itself, or the folders in it.
fn look_in(root: &Path) -> Result<Vec<Found>, String> {
    fn walk(dir: &Path, deep: usize, out: &mut Vec<Result<Found, String>>) {
        if dir.join("SKILL.md").is_file() {
            return out.push(describe(dir));
        }
        let mut inner: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                !name.starts_with('.') && name != "node_modules" || matches!(&*name, ".claude" | ".agents")
            })
            .map(|e| e.path())
            .collect();
        inner.sort();
        for dir in inner {
            if deep > 0 && out.len() < SKILLS {
                walk(&dir, deep - 1, out);
            }
        }
    }
    if !root.is_dir() {
        return Err("There is no such folder".to_owned());
    }
    let mut all = Vec::new();
    walk(root, DEEP, &mut all);
    match all.len() {
        0 => Err("There is no skill in it: a skill is a folder with a SKILL.md".to_owned()),
        1 => all.remove(0).map(|one| vec![one]),
        // One that is wrong does not keep the others from being added.
        _ => {
            let (good, bad): (Vec<_>, Vec<_>) = all.into_iter().partition(Result::is_ok);
            match bad.into_iter().next().filter(|_| good.is_empty()) {
                Some(wrong) => wrong.map(|one| vec![one]),
                None => Ok(good.into_iter().flatten().collect()),
            }
        }
    }
}

fn describe(folder: &Path) -> Result<Found, String> {
    let text = std::fs::read_to_string(folder.join("SKILL.md")).map_err(|e| format!("Its SKILL.md does not read: {e}"))?;
    let head = text.trim_start_matches('\u{feff}').strip_prefix("---").and_then(|t| t.split_once("\n---")).map_or("", |(head, _)| head);
    let head: serde_yaml_ng::Value = serde_yaml_ng::from_str(head).unwrap_or_default();
    let word = |key: &str| match head.get(key) {
        Some(serde_yaml_ng::Value::String(s)) => line(s),
        Some(serde_yaml_ng::Value::Sequence(all)) => all.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(", "),
        _ => String::new(),
    };
    let own = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = [plain(&word("name")), plain(&own)].into_iter().find(|n| !n.is_empty()).ok_or("It has no name")?;
    let mut found = Found { name, about: word("description"), folder: folder.to_owned(), files: Vec::new(), runs: Vec::new(), uses: word("allowed-tools"), left: Vec::new() };
    let mut bytes = 0;
    files(folder, "", &mut found, &mut bytes)?;
    if found.about.is_empty() {
        return Err(format!("{} does not say what it is for: its SKILL.md has no description", found.name));
    }
    Ok(found)
}

/// Lists what is under `dir`, which is `at` in the skill.
fn files(dir: &Path, at: &str, found: &mut Found, bytes: &mut u64) -> Result<(), String> {
    let mut all: Vec<_> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().collect();
    all.sort_by_key(std::fs::DirEntry::file_name);
    for one in all {
        let name = one.file_name().to_string_lossy().into_owned();
        let path = format!("{at}{name}");
        let kind = one.file_type().map_err(|e| e.to_string())?;
        if name == ".git" {
            continue;
        }
        if kind.is_dir() {
            files(&one.path(), &format!("{path}/"), found, bytes)?;
        } else if kind.is_file() {
            *bytes += one.metadata().map_or(0, |m| m.len());
            if is_run(&one.path()) {
                found.runs.push(path.clone());
            }
            found.files.push(path);
        } else {
            found.left.push(path);
        }
        if found.files.len() > FILES || *bytes > BYTES {
            return Err(format!("{} is too large: a skill holds up to {FILES} files and {} MB", found.name, BYTES >> 20));
        }
    }
    Ok(())
}

/// Whether the file is a script or a program, by its name or its first bytes.
fn is_run(path: &Path) -> bool {
    use std::io::Read;
    const RUNS: [&str; 16] =
        ["sh", "bash", "zsh", "command", "py", "js", "mjs", "cjs", "ts", "rb", "pl", "ps1", "bat", "cmd", "exe", "applescript"];
    let ends = path.extension().is_some_and(|e| RUNS.iter().any(|r| e.eq_ignore_ascii_case(r)));
    let mut first = [0; 4];
    let read = std::fs::File::open(path).and_then(|mut f| f.read(&mut first)).unwrap_or(0);
    let program = [&b"#!"[..], b"\x7fELF", b"MZ", b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe"];
    ends || program.iter().any(|p| first[..read].starts_with(p))
}

/// Copies `found` under `skills`, in place of one of its name.
fn keep(found: &Found, skills: &Path) -> Result<(), String> {
    if describe(&found.folder)? != *found {
        return Err("It has changed since ick looked. Look at it again".to_owned());
    }
    let (to, fresh) = (skills.join(&found.name), skills.join(format!(".{}", found.name)));
    let copy = || -> std::io::Result<()> {
        let _ = std::fs::remove_dir_all(&fresh);
        for file in &found.files {
            let to = fresh.join(file);
            if let Some(dir) = to.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::copy(found.folder.join(file), to)?;
        }
        match std::fs::remove_dir_all(&to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => std::fs::rename(&fresh, &to),
        }
    };
    copy().map_err(|e| {
        let _ = std::fs::remove_dir_all(&fresh);
        format!("The skill was not copied: {e}")
    })
}

/// What a link leads to.
#[derive(Debug, PartialEq, Eq)]
enum Leads {
    /// One text, the skill itself.
    Text(String),
    /// A repository, and the folder in it that is looked in.
    Repository { url: String, branch: Option<String>, within: String },
}

fn leads(link: &str) -> Result<Leads, String> {
    let rest = link.strip_prefix("https://").ok_or("A link has to begin with https://")?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest).trim_end_matches('/');
    let mut parts = rest.split('/');
    let host = parts.next().unwrap_or_default();
    if host.is_empty() || host.contains('@') {
        return Err("That is not a link to a skill".to_owned());
    }
    let parts: Vec<&str> = parts.collect();
    if parts.iter().any(|p| matches!(*p, "" | "." | "..")) {
        return Err("That is not a link to a skill".to_owned());
    }
    Ok(match (host, &parts[..]) {
        ("github.com", [who, what, "blob", branch, file @ ..]) if !file.is_empty() => {
            Leads::Text(format!("https://raw.githubusercontent.com/{who}/{what}/{branch}/{}", file.join("/")))
        }
        ("github.com", [who, what, "tree", branch, within @ ..]) => Leads::Repository {
            url: format!("https://github.com/{who}/{what}"),
            branch: Some((*branch).to_owned()),
            within: within.join("/"),
        },
        _ if rest.to_ascii_lowercase().ends_with(".md") => Leads::Text(format!("https://{rest}")),
        _ => Leads::Repository { url: format!("https://{rest}"), branch: None, within: String::new() },
    })
}

/// Fetches what `link` leads to into `into`. The folder to look in.
fn fetch(machine: &Machine, link: &str, into: &Path) -> Result<PathBuf, String> {
    match leads(link)? {
        Leads::Text(url) => {
            let text = (machine.text)(&url)?;
            std::fs::write(into.join("SKILL.md"), text).map_err(|e| e.to_string())?;
            Ok(into.to_owned())
        }
        Leads::Repository { url, branch, within } => {
            let git = (machine.find)("git").ok_or("It takes git to fetch this link, and there is none on this computer. Fetch it yourself and add its folder")?;
            let to = into.join("it");
            // Nothing is asked for in a terminal nobody sees, and nothing
            // but this address is fetched.
            let args = ["-c", "core.symlinks=false", "-c", "protocol.allow=never", "-c", "protocol.https.allow=always", "clone", "--quiet", "--depth=1", "--no-tags"];
            let mut args: Vec<String> = args.map(str::to_owned).into();
            args.extend(branch.map(|b| format!("--branch={b}")));
            args.extend(["--".to_owned(), url, to.display().to_string()]);
            let mut env = path_env(&git);
            env.extend([("GIT_TERMINAL_PROMPT", "0"), ("GIT_LFS_SKIP_SMUDGE", "1")].map(|(k, v)| (k.to_owned(), v.to_owned())));
            match (machine.run)(&Invocation::new(&git, args, &env)) {
                Ok((true, _)) => Ok(to.join(within)),
                Ok((false, said)) => Err(format!("The link was not fetched: {}", said.lines().last().unwrap_or("git did not say why"))),
                Err(e) => Err(format!("The link was not fetched: {e}")),
            }
        }
    }
}

/// The skills a folder or a link offers, until the owner has said which.
pub struct Offer {
    pub from: String,
    /// None while it is being looked at.
    pub found: Option<Result<Vec<Found>, String>>,
    coming: Option<Receiver<Looked>>,
    /// Where a link was fetched to.
    _held: Option<TempDir>,
}

type Looked = (Result<Vec<Found>, String>, Option<TempDir>);

// ---------- servers of tools ----------

/// How a server is reached.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    Command { program: String, args: Vec<String> },
    Link { url: String },
}

impl Default for Runs {
    fn default() -> Self {
        Runs::Command { program: String::new(), args: Vec::new() }
    }
}

/// A tool of a server's.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tool {
    pub name: String,
    pub about: String,
}

/// A server of tools the owner added.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Server {
    pub name: String,
    pub runs: Runs,
    /// The names of its keys: variables of the program, or headers. What
    /// they are is where the system keeps passwords.
    pub keys: Vec<String>,
    pub on: On,
    /// What it brought when it was asked last.
    pub tools: Vec<Tool>,
}

/// Names that mean something else to Claude, to Codex or to Studio.
const TAKEN: [&str; 6] = [super::MCP, "workspace", "computer-use", "claude-in-chrome", "claude-preview", "claude-browser"];

const USE_KEYS: &str = "Put the key under Keys and remove it from the command or link. ick saves the command or link in your settings.";

/// Values of named credentials go through the masked key fields. Match
/// the usual header, option and environment spellings, including camel case.
fn credential(name: &str) -> bool {
    let lower = name.trim_start_matches('-').to_ascii_lowercase().replace('_', "-");
    let last = lower.rsplit('-').next().unwrap_or_default();
    matches!(last, "key" | "apikey" | "token" | "accesstoken" | "authorization" | "password" | "secret" | "bearer" | "auth")
}

fn key_argument(arg: &str) -> bool {
    arg.split_whitespace().any(|word| {
        let name = word.split(['=', ':']).next().unwrap_or_default();
        ((word.starts_with('-') || name != word) && credential(name))
            || word.eq_ignore_ascii_case("bearer")
            || word.starts_with("sk-")
    })
}

impl Server {
    pub(crate) fn checked_name(name: &str) -> Result<&str, String> {
        let name = name.trim();
        if name.is_empty() || name.len() > 32 || plain(name) != name {
            return Err("A name has small letters, numbers and dashes".to_owned());
        }
        if TAKEN.contains(&name) {
            return Err(format!("{name} is a name of ick's or of the assistant's own"));
        }
        Ok(name)
    }

    /// The server that `line`, a command or a link, is.
    pub fn of(name: &str, line: &str) -> Result<Self, String> {
        let name = Self::checked_name(name)?;
        let line = line.trim();
        let runs = if line.contains("://") {
            let near = ["http://localhost", "http://127.0.0.1", "http://[::1]"];
            let here = near.iter().any(|n| line.strip_prefix(n).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])));
            if !line.starts_with("https://") && !here {
                return Err("A link has to begin with https://".to_owned());
            }
            if line.contains(char::is_whitespace) {
                return Err("That is not a link to a server".to_owned());
            }
            // Parse locally, with the same URL parser the request uses. This
            // also recognises a key name written with percent escapes.
            let request = ureq::get(line);
            let parsed = request.request_url().map_err(|_| "That is not a link to a server")?;
            let url = parsed.as_url();
            if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some()
                || url.query_pairs().any(|(name, value)| credential(&name) || value.starts_with("sk-"))
            {
                return Err(USE_KEYS.to_owned());
            }
            Runs::Link { url: line.to_owned() }
        } else {
            let mut words = words(line)?.into_iter();
            let program = words.next().ok_or("Type the command that starts it, or its link")?;
            if program.contains('=') {
                return Err("Put what is before the command, NAME=value, under Keys".to_owned());
            }
            let args: Vec<_> = words.collect();
            if args.iter().any(|arg| key_argument(arg)) {
                return Err(USE_KEYS.to_owned());
            }
            Runs::Command { program, args }
        };
        Ok(Self { name: name.to_owned(), runs, ..Self::default() })
    }

    /// What it runs, or where it is, in full.
    pub fn line(&self) -> String {
        match &self.runs {
            Runs::Link { url } => url.clone(),
            Runs::Command { program, args } => {
                let quoted = |w: &String| if w.is_empty() || w.contains([' ', '"', '\'']) { format!("{w:?}") } else { w.clone() };
                std::iter::once(program).chain(args).map(quoted).collect::<Vec<_>>().join(" ")
            }
        }
    }
}

/// Whether `name` can be a key's: a variable's or a header's.
fn key_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}

/// `line` as a shell takes it apart, with nothing put in for anything.
fn words(line: &str) -> Result<Vec<String>, String> {
    let (mut out, mut word, mut quote) = (Vec::new(), None::<String>, None);
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            // Before anything else it is a letter of a path on Windows.
            (Some('"') | None, '\\') if chars.peek().is_some_and(|n| matches!(n, '"' | '\'' | ' ' | '\\')) => {
                word.get_or_insert_default().extend(chars.next());
            }
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (_, c) => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err("A quote is not closed".to_owned());
    }
    out.extend(word);
    Ok(out)
}

/// The test of a server's connection.
pub enum Test {
    Asking(Receiver<Result<Vec<Tool>, String>>),
    Went(Result<usize, String>),
}

/// What is under way with the skills and the servers.
#[derive(Default)]
pub struct Extras {
    pub offer: Option<Offer>,
    /// By the server's name.
    pub tests: HashMap<String, Test>,
}

fn wake() {
    #[cfg(any(unix, windows))]
    crate::api::server::wake();
}

impl Settings {
    /// What the rules say of the added skills that are on with `package`.
    pub(super) fn skills_told(&self, package: Option<&str>, root: &Path) -> String {
        let on: Vec<String> = self
            .skills
            .iter()
            .filter(|s| s.on.here(package))
            .map(|s| format!("{} ({}): {}", s.name, folder(root).join(&s.name).join("SKILL.md").display(), s.about))
            .collect();
        if on.is_empty() {
            return String::new();
        }
        format!(
            " The owner added these skills. Before work that one of them fits, read its file whole and follow it; paths in it are \
             from its folder. {}",
            on.join("; ")
        )
    }

    /// The added servers that are on with `package`, as they are started.
    /// `file` is where these settings are kept.
    pub(super) fn servers_on(&self, package: Option<&str>, file: &Path) -> Vec<(String, ToolServer)> {
        let Ok(program) = std::env::current_exe() else { return Vec::new() };
        let start = |s: &Server| ToolServer {
            program: program.clone(),
            args: vec![serve::VERB.to_owned(), file.display().to_string(), s.name.clone()],
            env: Vec::new(),
        };
        self.servers.iter().filter(|s| s.on.here(package)).map(|s| (s.name.clone(), start(s))).collect()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The package that a skill or a server is turned on or off for.
    pub fn assistant_package(&self) -> Option<String> {
        self.edit_target().filter(|p| p != SCRATCH)
    }

    /// The lines of the guide's page and Studio's own skills for what is in
    /// front.
    pub(super) fn assistant_fitting(&self) -> Vec<String> {
        let off = &self.assistant.settings().own_off;
        let (page, skills) = fitting(self);
        let own = skills.iter().filter(|id| !off.contains(**id)).filter_map(|id| OWN.iter().find(|o| o.id == *id));
        let guide = (!page.is_empty()).then(|| format!("guide:{page}: how this editor works"));
        guide.into_iter().chain(own.map(|o| format!("doc:skills/{}: {}", o.id, o.about))).collect()
    }

    /// Looks at the skills in a folder or behind a link. Nothing is added.
    pub fn assistant_look_at(&mut self, from: &str) {
        self.assistant_open();
        let from = from.trim().to_owned();
        let (tx, rx) = mpsc::channel();
        let (machine, place) = (self.assistant.links.machine.clone(), from.clone());
        let look = move || -> Looked {
            if !place.contains("://") {
                return (look_in(Path::new(&place)), None);
            }
            let held = match TempDir::with_prefix("ick-skill-") {
                Ok(held) => held,
                Err(e) => return (Err(e.to_string()), None),
            };
            let found = fetch(&machine, &place, held.path()).and_then(|dir| look_in(&dir));
            (found, Some(held))
        };
        let spawned = std::thread::Builder::new().name("assistant-skill".into()).spawn(move || {
            let _ = tx.send(look());
            wake();
        });
        let failed = spawned.err().map(|e| Err(e.to_string()));
        self.assistant.extras.offer = Some(Offer { from, coming: failed.is_none().then_some(rx), found: failed, _held: None });
    }

    /// Adds skill `n` of those offered, on everywhere.
    pub fn assistant_add_skill(&mut self, n: usize) -> Result<(), String> {
        let offer = self.assistant.extras.offer.as_ref().ok_or("There is nothing to add")?;
        let found = offer.found.as_ref().and_then(|f| f.as_ref().ok()).and_then(|f| f.get(n)).ok_or("There is nothing to add")?;
        keep(found, &folder(&self.data_root()))?;
        let skill = Skill { name: found.name.clone(), about: found.about.clone(), from: offer.from.clone(), on: On::Everywhere };
        self.assistant_settings(|s| match s.skills.iter_mut().find(|had| had.name == skill.name) {
            Some(had) => (had.about, had.from) = (skill.about, skill.from),
            None => s.skills.push(skill),
        });
        Ok(())
    }

    pub fn assistant_remove_skill(&mut self, name: &str) -> Result<(), String> {
        if plain(name) == name && !name.is_empty() {
            match std::fs::remove_dir_all(folder(&self.data_root()).join(name)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(format!("The skill's files are still there: {e}")),
                _ => {}
            }
        }
        self.assistant_settings(|s| s.skills.retain(|had| had.name != name));
        Ok(())
    }

    pub fn assistant_turn_skill(&mut self, name: &str, to: Turn) {
        let package = self.assistant_package();
        self.assistant_settings(|s| {
            if let Some(skill) = s.skills.iter_mut().find(|had| had.name == name) {
                skill.on.turn(to, package.as_deref());
            }
        });
    }

    pub fn assistant_turn_own(&mut self, id: &str, on: bool) {
        self.assistant_settings(|s| {
            if on {
                s.own_off.remove(id);
            } else {
                s.own_off.insert(id.to_owned());
            }
        });
    }

    /// Adds `server`, on everywhere, with its keys. Nothing of it is run
    /// before a conversation begins or it is tested.
    pub fn assistant_add_server(&mut self, mut server: Server, keys: Vec<(String, String)>) -> Result<(), String> {
        self.assistant_open();
        if self.assistant.settings().servers.iter().any(|had| had.name == server.name) {
            return Err(format!("There is a {} already", server.name));
        }
        if let Some((name, _)) = keys.iter().find(|(name, value)| !key_name(name) || value.trim().is_empty()) {
            return Err(if key_name(name) { format!("{name} has no value") } else { "A key's name has letters, numbers, _ and -".to_owned() });
        }
        let kept = self.assistant.links.machine.keys.clone();
        for (name, value) in &keys {
            if let Err(why) = kept.set_secret(&server.name, name, value.trim()) {
                // All of them or none.
                keys.iter().for_each(|(name, _)| drop(kept.set_secret(&server.name, name, "")));
                return Err(why);
            }
        }
        server.keys = keys.into_iter().map(|(name, _)| name).collect();
        server.on = On::Everywhere;
        self.assistant_settings(|s| s.servers.push(server));
        Ok(())
    }

    /// Takes a server away, and its keys.
    pub fn assistant_remove_server(&mut self, name: &str) -> Result<(), String> {
        let settings = self.assistant.settings();
        let Some(server) = settings.servers.iter().find(|s| s.name == name) else { return Ok(()) };
        for key in &server.keys {
            self.assistant.links.machine.keys.set_secret(name, key, "")?;
        }
        self.assistant.extras.tests.remove(name);
        self.assistant_settings(|s| s.servers.retain(|had| had.name != name));
        Ok(())
    }

    pub fn assistant_turn_server(&mut self, name: &str, to: Turn) {
        let package = self.assistant_package();
        self.assistant_settings(|s| {
            if let Some(server) = s.servers.iter_mut().find(|had| had.name == name) {
                server.on.turn(to, package.as_deref());
            }
        });
    }

    /// Starts a server, asks it what it brings, and ends it.
    pub fn assistant_test_server(&mut self, name: &str) {
        let Some(server) = self.assistant.settings().servers.into_iter().find(|s| s.name == name) else { return };
        let machine = self.assistant.links.machine.clone();
        let (tx, rx) = mpsc::channel();
        let ask = move || {
            let went = serve::secrets(&server, &*machine.keys).and_then(|keys| (machine.tools)(&server, keys));
            let _ = tx.send(went);
            wake();
        };
        let test = match std::thread::Builder::new().name("assistant-server".into()).spawn(ask) {
            Ok(_) => Test::Asking(rx),
            Err(e) => Test::Went(Err(e.to_string())),
        };
        self.assistant.extras.tests.insert(name.to_owned(), test);
    }

    /// Takes what was looked at and tested since the last look.
    pub(super) fn poll_extras(&mut self) {
        if let Some(offer) = &mut self.assistant.extras.offer
            && let Some(rx) = &offer.coming
        {
            match rx.try_recv() {
                Ok((found, held)) => (offer.found, offer._held, offer.coming) = (Some(found), held, None),
                Err(TryRecvError::Disconnected) => (offer.found, offer.coming) = (Some(Err("It was not looked at".to_owned())), None),
                Err(TryRecvError::Empty) => {}
            }
        }
        let mut brought = Vec::new();
        for (name, test) in &mut self.assistant.extras.tests {
            let Test::Asking(rx) = test else { continue };
            let went = match rx.try_recv() {
                Ok(went) => went,
                Err(TryRecvError::Disconnected) => Err("It was not asked".to_owned()),
                Err(TryRecvError::Empty) => continue,
            };
            *test = Test::Went(went.as_ref().map(Vec::len).map_err(Clone::clone));
            brought.extend(went.ok().map(|tools| (name.clone(), tools)));
        }
        for (name, tools) in brought {
            self.assistant_settings(|s| {
                if let Some(server) = s.servers.iter_mut().find(|had| had.name == name) {
                    server.tools = tools;
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Bench, done, init};
    use super::*;
    use std::sync::{Arc, Mutex};

    const SKILL: &str = "---\nname: Rock Garden\ndescription: >\n  Places rocks.\n  Use it for cliffs.\nallowed-tools: [Bash, Read]\n---\n# Rocks\n";

    fn skill(dir: &Path) {
        std::fs::create_dir_all(dir.join("scripts")).unwrap();
        std::fs::write(dir.join("SKILL.md"), SKILL).unwrap();
        std::fs::write(dir.join("scripts/place"), "#!/bin/sh\n").unwrap();
        std::fs::write(dir.join("scripts/notes.txt"), "text").unwrap();
    }

    /// Waits for the thread that looks or asks.
    fn settle(b: &mut Bench, done: impl Fn(&App) -> bool) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while !done(&b.app) {
            assert!(std::time::Instant::now() < until, "it did not end");
            std::thread::sleep(std::time::Duration::from_millis(5));
            b.app.poll_assistant();
        }
    }

    fn looked(app: &App) -> bool {
        app.assistant.extras.offer.as_ref().is_some_and(|o| o.found.is_some())
    }

    #[test]
    fn a_thing_is_on_everywhere_or_with_the_packages_picked() {
        let mut on = On::default();
        on.turn(Turn::Here, Some("a"));
        on.turn(Turn::Here, Some("b"));
        assert_eq!((on.here(Some("a")), on.here(Some("c")), on.here(None)), (true, false, false));
        assert_eq!(on.elsewhere(Some("a")), 1);
        on.turn(Turn::Off, Some("a"));
        assert_eq!((on.state(Some("a")), on.state(Some("b"))), (Turn::Off, Turn::Here), "the other keeps it");
        on.turn(Turn::Everywhere, Some("a"));
        assert!(on.here(None) && on.here(Some("c")));
        on.turn(Turn::Here, None);
        assert_eq!(on, On::Everywhere, "with no package there is no here");
        on.turn(Turn::Off, Some("a"));
        assert_eq!(on, On::Off);
    }

    #[test]
    fn a_skill_says_what_it_can_run_before_it_is_added() {
        let dir = tempfile::tempdir().unwrap();
        skill(&dir.path().join("skills/rocks"));
        std::fs::create_dir_all(dir.path().join("skills/broken")).unwrap();
        std::fs::write(dir.path().join("skills/broken/SKILL.md"), "no head").unwrap();
        let found = look_in(dir.path()).unwrap();
        assert_eq!(found.len(), 1, "the one that says nothing of itself is left out: {found:?}");
        let one = &found[0];
        assert_eq!((one.name.as_str(), one.about.as_str(), one.uses.as_str()), ("rock-garden", "Places rocks. Use it for cliffs.", "Bash, Read"));
        assert_eq!(one.files, ["SKILL.md", "scripts/notes.txt", "scripts/place"]);
        assert_eq!(one.runs, ["scripts/place"]);
        assert!(look_in(&dir.path().join("skills/broken")).unwrap_err().contains("no description"));
        assert!(look_in(&dir.path().join("skills/rocks/scripts")).unwrap_err().contains("no skill"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_a_skill_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        skill(dir.path());
        std::os::unix::fs::symlink("/etc", dir.path().join("etc")).unwrap();
        let found = look_in(dir.path()).unwrap();
        assert_eq!(found[0].left, ["etc"]);
        assert!(!found[0].files.iter().any(|f| f.starts_with("etc")));
    }

    #[test]
    fn a_link_leads_to_a_text_or_a_repository() {
        let text = |url: &str| Ok(Leads::Text(url.into()));
        let repo = |url: &str, branch: Option<&str>, within: &str| {
            Ok(Leads::Repository { url: url.into(), branch: branch.map(str::to_owned), within: within.into() })
        };
        assert_eq!(leads("https://github.com/a/b"), repo("https://github.com/a/b", None, ""));
        assert_eq!(leads("https://github.com/a/b/tree/main/skills/c/"), repo("https://github.com/a/b", Some("main"), "skills/c"));
        assert_eq!(leads("https://github.com/a/b/blob/main/c/SKILL.md"), text("https://raw.githubusercontent.com/a/b/main/c/SKILL.md"));
        assert_eq!(leads("https://example.com/SKILL.md?x=1"), text("https://example.com/SKILL.md"));
        assert_eq!(leads("https://example.com/a.git"), repo("https://example.com/a.git", None, ""));
        for wrong in ["http://example.com/a", "file:///a", "https://", "https://me:word@example.com/a", "https://github.com/a/b/tree/main/../../c"] {
            assert!(leads(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn a_skill_is_copied_on_a_yes_and_told_of_where_it_is_on() {
        let dir = tempfile::tempdir().unwrap();
        skill(dir.path());
        let mut b = Bench::new();
        b.app.assistant_look_at(&dir.path().display().to_string());
        settle(&mut b, looked);
        let kept = folder(&b.app.data_root()).join("rock-garden");
        assert!(!kept.exists() && b.app.assistant.settings().skills.is_empty(), "looking adds nothing");
        b.app.assistant_add_skill(0).unwrap();
        assert!(kept.join("scripts/place").is_file());
        b.asks("hello");
        let args = b.started().remove(0).args.join(" ");
        assert!(args.contains("rock-garden (") && args.contains("Places rocks."), "{args}");
        assert!(args.contains("--add-dir="), "it can read the files: {args}");
        b.says(&[init("s1"), done()]);
        b.app.assistant_turn_skill("rock-garden", Turn::Off);
        let id = b.app.assistant.shown.clone().unwrap();
        b.app.assistant_send(&id, super::super::wire::Message::text("again")).unwrap();
        let started = b.started();
        assert_eq!(started.len(), 2, "the next answer has the new choice");
        assert!(!started[1].args.join(" ").contains("rock-garden"));
        b.app.assistant_remove_skill("rock-garden").unwrap();
        assert!(!kept.exists());
    }

    #[test]
    fn one_that_changed_after_it_was_shown_is_not_added() {
        let dir = tempfile::tempdir().unwrap();
        skill(dir.path());
        let mut b = Bench::new();
        b.app.assistant_look_at(&dir.path().display().to_string());
        settle(&mut b, looked);
        std::fs::write(dir.path().join("scripts/more.sh"), "").unwrap();
        assert!(b.app.assistant_add_skill(0).unwrap_err().contains("changed"));
        assert!(b.app.assistant.settings().skills.is_empty());
    }

    #[test]
    fn a_link_is_fetched_with_git_that_asks_nothing() {
        let mut b = Bench::new();
        let ran: Arc<Mutex<Vec<Invocation>>> = Arc::default();
        let log = ran.clone();
        b.app.assistant.links.machine.run = Arc::new(move |inv| {
            log.lock().unwrap().push(inv.clone());
            skill(&Path::new(inv.args.last().unwrap()).join("skills/rocks"));
            Ok((true, String::new()))
        });
        b.app.assistant_look_at("https://github.com/a/b/tree/main/skills");
        settle(&mut b, looked);
        let offer = b.app.assistant.extras.offer.as_ref().unwrap();
        assert_eq!(offer.found.as_ref().unwrap().as_ref().unwrap()[0].name, "rock-garden");
        let ran = ran.lock().unwrap();
        let git = ran.iter().find(|i| i.program.ends_with("git")).unwrap();
        assert!(git.args.contains(&"--branch=main".to_owned()) && git.args.contains(&"https://github.com/a/b".to_owned()), "{:?}", git.args);
        assert!(git.env.contains(&("GIT_TERMINAL_PROMPT".into(), "0".into())));
    }

    #[test]
    fn a_command_is_taken_apart_as_a_shell_does() {
        assert_eq!(words(r#"npx -y "@a/b c" 'd "e"' f\ g """#).unwrap(), ["npx", "-y", "@a/b c", "d \"e\"", "f g", ""]);
        assert_eq!(words(r"C:\tools\it.exe --x").unwrap(), [r"C:\tools\it.exe", "--x"]);
        assert!(words("a 'b").is_err());
        let made = Server::of("files", "npx -y files \"/a b\"").unwrap();
        assert_eq!(made.line(), "npx -y files \"/a b\"");
        for (name, line) in [("studio", "x"), ("A b", "x"), ("", "x"), ("a", ""), ("a", "KEY=1 x"), ("a", "http://example.com"), ("a", "http://localhost.example.com/"), ("a", "https://me@example.com/")] {
            assert!(Server::of(name, line).is_err(), "{name} {line}");
        }
        assert!(Server::of("near", "http://localhost:3000/mcp").is_ok());
    }

    #[test]
    fn a_server_needs_its_keys_in_the_separate_fields() {
        for line in [
            "npx notes --api-key private", "notes --token=private", "notes NOTES_KEY=private",
            "notes --header 'Authorization: Bearer private'", "notes -H 'X-Api-Key: private'",
            "https://owner:private@example.com/", "https://example.com/mcp?api%5Fkey=private",
            "https://example.com/mcp?group=notes&accessToken=private",
        ] {
            assert_eq!(Server::of("notes", line).unwrap_err(), USE_KEYS);
        }
        assert!(Server::of("notes", "https://example.com/mcp?group=notes").is_ok());
    }

    #[test]
    fn a_servers_keys_are_in_no_file_and_on_no_command_line() {
        let mut b = Bench::new();
        let server = Server::of("notes", "npx notes").unwrap();
        b.app.assistant_add_server(server.clone(), vec![("NOTES_KEY".into(), "invented.key/1".into())]).unwrap();
        assert!(b.app.assistant_add_server(server, Vec::new()).unwrap_err().contains("already"));
        let file = std::fs::read_to_string(b.app.data_root().join("studio/assistant.json")).unwrap();
        assert!(file.contains("NOTES_KEY") && !file.contains("invented"), "{file}");
        b.asks("hello");
        let start = b.started().remove(0);
        let all = format!("{:?} {:?}", start.args, start.env);
        assert!(all.contains(serve::VERB) && all.contains("notes") && !all.contains("invented"), "{all}");
        assert!(!all.contains("mcp__notes"), "its tools are asked about: {all}");
        b.app.assistant_remove_server("notes").unwrap();
        assert_eq!(b.app.assistant.links.machine.keys.secret("notes", "NOTES_KEY"), None);
    }

    #[test]
    fn a_test_shows_the_tools_a_server_brings() {
        let mut b = Bench::new();
        b.app.assistant.links.machine.tools = Arc::new(|server, keys| match server.name.as_str() {
            "good" => Ok(vec![Tool { name: format!("look-{}", keys.len()), about: String::new() }]),
            _ => Err("It ended".to_owned()),
        });
        b.app.assistant_add_server(Server::of("good", "it").unwrap(), vec![("K".into(), "v".into())]).unwrap();
        b.app.assistant_add_server(Server::of("bad", "it").unwrap(), Vec::new()).unwrap();
        b.app.assistant_test_server("good");
        b.app.assistant_test_server("bad");
        settle(&mut b, |app| app.assistant.extras.tests.values().all(|t| matches!(t, Test::Went(_))));
        let extras = &b.app.assistant.extras;
        assert!(matches!(&extras.tests["good"], Test::Went(Ok(1))));
        assert!(matches!(&extras.tests["bad"], Test::Went(Err(why)) if why == "It ended"));
        assert_eq!(b.app.assistant.settings().servers[0].tools[0].name, "look-1");
    }

    #[test]
    fn every_page_that_fits_is_one_there_is() {
        for own in OWN {
            assert!(!own.name.is_empty() && !own.about.is_empty(), "{}", own.id);
        }
        for page in ["level", "cinematic", "short-film", "sky", "picture", "material", "model", "rig", "sound", "effect", "building", "tags", "voice", "game-types", "hud", "packages", "playing"] {
            assert!(crate::app::guide::known(page).is_some(), "{page}");
        }
    }
}
