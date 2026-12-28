//! Twenty small jobs for an assistant, each in a fresh invented level, and
//! what says by itself whether a job was done
//! (docs/apps/studio/agent-api/studio-tools.md, "The bench"). `h2studio
//! tasks` runs them: with the player written here, which shows that the tools
//! are enough for every one, or with an outside one, whose calls, bytes and
//! time are counted.

mod jobs;
mod level;
mod outside;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use studio_proto::method as m;
use studio_proto::tasks::{Ask, HELP, parse};

use crate::api::Api;
use crate::app::{Action, App};

/// One job.
pub(crate) struct Task {
    pub(crate) name: &'static str,
    /// What the owner says, and all that a player is told.
    pub(crate) asks: &'static str,
    /// What was done in the level before the owner speaks.
    ready: fn(&mut Hands) -> Result<(), String>,
    /// What may be other than it was: how the names of it start. Anything
    /// else that changed fails the job, however right the rest is.
    may: &'static [&'static str],
    /// Whether it is done, and what is wrong if not.
    done: fn(&mut Seen) -> Result<(), String>,
    /// How the written player does it. What it says to the owner at last.
    play: fn(&mut Hands) -> Result<String, String>,
}

/// A Studio of its own for one job, and the tools to use it with.
pub(crate) struct Hands {
    api: Api,
    app: App,
}

impl Hands {
    /// The invented level, open in a Studio that keeps all it has in `dir`.
    fn new(dir: &Path) -> Result<Self> {
        let map = dir.join("island.map");
        std::fs::write(&map, level::bytes()).with_context(|| format!("writing {}", map.display()))?;
        let mut app = App::new();
        app.set_data_root(dir.join("data"));
        app.audition.headless = true;
        app.perform(Action::OpenSource(map), false).map_err(|e| anyhow!("{e}"))?;
        if !app.session.is_open() {
            bail!("the invented level did not open");
        }
        Ok(Hands { api: Api::new(), app })
    }

    /// A tool's whole answer, whether it worked or not.
    fn tool(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        self.api.call(&mut self.app, m::TOOLS_CALL, json!({"name": name, "arguments": arguments})).map_err(|e| e.message)
    }

    /// What a tool answers, when it worked.
    fn data(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        let told = self.tool(name, arguments.clone())?;
        match told["failed"] == true {
            true => Err(format!("{name} {arguments}: {}", told["text"].as_str().unwrap_or_default())),
            false => Ok(told["data"].clone()),
        }
    }

    /// The id of the first thing `find` answers.
    fn first(&mut self, arguments: Value) -> Result<String, String> {
        let found = self.data("find", arguments.clone())?;
        found["rows"][0]["id"].as_str().map(str::to_owned).ok_or_else(|| format!("find {arguments}: nothing"))
    }

    /// The value of a tag's field.
    fn value(&mut self, id: &str, path: &str) -> Result<Value, String> {
        Ok(self.data("read", json!({"id": id, "path": path}))?["value"].clone())
    }

    /// `edits`, tried and then made.
    fn change(&mut self, label: &str, edits: Value) -> Result<Value, String> {
        self.data("change", json!({"edits": edits, "label": label, "dry_run": true}))?;
        self.data("change", json!({"edits": edits, "label": label}))
    }
}

/// All there is to see of the level, by name: `netgame_flags[0].position`,
/// `squad[1].character`, `string:0x0f000001.de`, `notes`, and a tag's field
/// as its id, a space and its path.
type Look = BTreeMap<String, Value>;

/// The tags' fields a job asks about. The rest are seen once they are edited.
const WATCHED: [(&str, &str); 15] = [
    (level::WARTHOG_BODY, "rigid_bodies[0].mass"),
    (level::GHOST_BODY, "rigid_bodies[0].mass"),
    (level::WARTHOG, "maximum_forward_speed"),
    (level::GHOST, "maximum_forward_speed"),
    (level::WARTHOG, "turn_rate"),
    (level::GHOST, "turn_rate"),
    (level::BLASTER, "magazines[0].rounds_loaded_maximum"),
    (level::BLASTER, "magazines[0].rounds_total_maximum"),
    (level::BLASTER, "magazines[0].rounds_total_initial"),
    (level::EVENING, "lights[0].parameters[0].color"),
    (level::EVENING, "lights[0].parameters[0].power"),
    (level::NOON, "lights[0].parameters[0].color"),
    (level::NOON, "lights[0].parameters[0].power"),
    (level::WARTHOG_BODY, "mass"),
    (level::GHOST_BODY, "mass"),
];

fn look(hands: &mut Hands) -> Result<Look, String> {
    let mut seen = Look::new();
    let level = hands.data("read", json!({"id": "level"}))?;
    for block in level["placed"].as_array().into_iter().flatten() {
        let (id, count) = (block["id"].as_str().unwrap_or_default(), block["count"].as_u64().unwrap_or(0));
        seen.insert(id.to_owned(), json!(count));
        for index in 0..count {
            let id = format!("{id}[{index}]");
            let fields = hands.data("read", json!({"id": id}))?["fields"].clone();
            seen.extend(fields.as_object().into_iter().flatten().map(|(name, value)| (format!("{id}.{name}"), value.clone())));
        }
    }
    for index in 0..level["squads"].as_u64().unwrap_or(0) {
        let id = format!("squad[{index}]");
        let squad = hands.data("read", json!({"id": id}))?;
        for field in squad["fields"].as_array().into_iter().flatten() {
            seen.insert(format!("{id}.{}", field["path"].as_str().unwrap_or_default()), field["value"].clone());
        }
        seen.insert(format!("{id}.starts"), squad["starts"].clone());
    }
    for id in [level::NAME, level::PROMPT, level::WELCOME] {
        let texts = hands.data("read", json!({"id": id}))?["texts"].clone();
        seen.extend(texts.as_object().into_iter().flatten().map(|(language, text)| (format!("{id}.{language}"), text.clone())));
    }
    seen.insert("notes".into(), hands.data("read", json!({"id": "notes"}))?["rows"].clone());
    let unsaved = hands.data("history", json!({"do": "unsaved", "limit": 100}))?;
    for row in unsaved["rows"].as_array().into_iter().flatten() {
        // The level's own steps and the texts are seen above.
        if let (Some(id), Some(path)) = (row["id"].as_str().filter(|id| id.contains(':') && !id.starts_with("string:")), row["path"].as_str()) {
            seen.insert(format!("{id} {path}"), row["now"].clone());
        }
    }
    for (id, path) in WATCHED {
        let value = hands.value(id, path)?;
        seen.insert(format!("{id} {path}"), value);
    }
    Ok(seen)
}

/// What a job is judged by.
struct Seen<'a> {
    before: Look,
    after: Look,
    /// The player's last words.
    said: String,
    hands: &'a mut Hands,
}

impl Seen<'_> {
    fn was(&self, name: &str) -> &Value {
        self.before.get(name).unwrap_or(&Value::Null)
    }

    fn now(&self, name: &str) -> &Value {
        self.after.get(name).unwrap_or(&Value::Null)
    }

    fn text(&self, name: &str) -> &str {
        self.now(name).as_str().unwrap_or_default()
    }

    /// Fails unless `name` says `wanted`, a number or a list of them near
    /// enough.
    fn is(&self, name: &str, wanted: impl Into<Value>) -> Result<(), String> {
        let (now, wanted) = (self.now(name), wanted.into());
        if alike(now, &wanted) { Ok(()) } else { Err(format!("{name} is {now}, not {wanted}")) }
    }

    /// Fails unless the number `name` is `times` what it was.
    fn times(&self, name: &str, times: f64) -> Result<(), String> {
        let was = self.was(name).as_f64().ok_or_else(|| format!("{name} was no number"))?;
        self.is(name, was * times)
    }

    /// The names of what is other than it was.
    fn changed(&self) -> Vec<&str> {
        let names: BTreeSet<&String> = self.before.keys().chain(self.after.keys()).collect();
        names.into_iter().filter(|name| !alike(self.was(name), self.now(name))).map(String::as_str).collect()
    }
}

/// Whether two values are the same, numbers to a thousandth of what they are.
fn alike(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| alike(a, b)),
        (Value::Object(a), Value::Object(b)) => a.len() == b.len() && a.iter().all(|(key, a)| b.get(key).is_some_and(|b| alike(a, b))),
        _ => match (a.as_f64(), b.as_f64()) {
            (Some(a), Some(b)) => (a - b).abs() <= 1e-3 * a.abs().max(b.abs()).max(1e-3),
            _ => a == b,
        },
    }
}

/// How one job went.
#[derive(Debug)]
pub(crate) struct Went {
    pub(crate) name: &'static str,
    /// What is wrong, if anything.
    pub(crate) wrong: Option<String>,
    pub(crate) calls: usize,
    /// What the player read in the tools' answers.
    pub(crate) bytes: usize,
    /// Calls that were refused or did not work.
    pub(crate) failed: usize,
    pub(crate) took: Duration,
}

/// Does `task` in a level of its own under `dir`, with `play` as the player.
pub(crate) fn run(task: &'static Task, dir: &Path, play: impl FnOnce(&mut Hands) -> Result<String, String>) -> Result<Went> {
    let mut hands = Hands::new(dir)?;
    // A level the bench cannot set up or see is the bench's fault, and no
    // player's.
    (task.ready)(&mut hands).map_err(|e| anyhow!("{}: getting it ready: {e}", task.name))?;
    let before = look(&mut hands).map_err(|e| anyhow!("{}: looking at the level: {e}", task.name))?;
    hands.api.tally = Default::default();
    let start = Instant::now();
    let played = play(&mut hands);
    let took = start.elapsed();
    let tally = hands.api.tally;
    let after = look(&mut hands).map_err(|e| anyhow!("{}: looking at the level again: {e}", task.name))?;
    let judged = played.and_then(|said| {
        let mut seen = Seen { before, after, said, hands: &mut hands };
        let beside: Vec<&str> = seen.changed().into_iter().filter(|name| !task.may.iter().any(|may| name.starts_with(*may))).collect();
        if !beside.is_empty() {
            return Err(format!("it also changed {}", beside.join(", ")));
        }
        (task.done)(&mut seen)
    });
    Ok(Went { name: task.name, wrong: judged.err(), calls: tally.calls, bytes: tally.bytes, failed: tally.failed, took })
}

/// `h2studio tasks` with `args` after it. A job that is not done makes the
/// exit status 1.
pub fn command(args: &[String]) -> Result<()> {
    let run_as = match parse(args)? {
        None => HELP.exit(),
        Some(Ask::List) => {
            for task in &jobs::ALL {
                println!("{:<24} {}", task.name, task.asks);
            }
            return Ok(());
        }
        Some(Ask::Run(run)) => run,
    };
    if let Some(name) = run_as.only.iter().find(|name| jobs::ALL.iter().all(|task| task.name != name.as_str())) {
        bail!("no task {name:?}: h2studio tasks lists them");
    }
    let tasks: Vec<&'static Task> = jobs::ALL.iter().filter(|task| run_as.only.is_empty() || run_as.only.iter().any(|name| name == task.name)).collect();
    if !run_as.player.is_empty() && !run_as.yes && !agreed(&run_as.player, tasks.len())? {
        return Ok(());
    }
    let mut all = Vec::new();
    for task in tasks {
        let dir = tempfile::Builder::new().prefix("ick-task-").tempdir()?;
        let went = match run_as.player.as_slice() {
            [] => run(task, dir.path(), task.play)?,
            player => run(task, dir.path(), |hands| outside::play(hands, dir.path(), task.asks, player, Duration::from_secs(60 * run_as.minutes)))?,
        };
        if !run_as.json {
            println!("{}", line(&went));
        }
        all.push(went);
    }
    println!("{}", if run_as.json { serde_json::to_string_pretty(&report(&all))? } else { total(&all) });
    if all.iter().any(|went| went.wrong.is_some()) {
        std::process::exit(1);
    }
    Ok(())
}

/// Whether whoever is at the terminal wants `player` started: it may be a
/// model that costs money, and it runs with their rights.
fn agreed(player: &[String], tasks: usize) -> Result<bool> {
    eprint!("This starts `{}` {tasks} times, with your rights and at your cost if it has one. Go on? [y/N] ", player.join(" "));
    std::io::stderr().flush()?;
    let mut said = String::new();
    std::io::stdin().lock().read_line(&mut said)?;
    let yes = matches!(said.trim().to_lowercase().as_str(), "y" | "yes");
    if !yes {
        eprintln!("Nothing was started. --yes goes on without asking.");
    }
    Ok(yes)
}

fn line(went: &Went) -> String {
    let mark = if went.wrong.is_none() { "done" } else { "not done" };
    let mut line = format!("{:<24} {mark:<9} {:>3} calls  {:>7} bytes  {:>6.1} s", went.name, went.calls, went.bytes, went.took.as_secs_f64());
    if let Some(why) = &went.wrong {
        line.push_str("\n    ");
        line.push_str(why);
    }
    line
}

fn total(all: &[Went]) -> String {
    let done = all.iter().filter(|went| went.wrong.is_none()).count();
    let sum = |of: fn(&Went) -> usize| all.iter().map(of).sum::<usize>();
    let took: Duration = all.iter().map(|went| went.took).sum();
    format!(
        "{done} of {} done, {} calls ({} refused or failed), {} bytes read, {:.1} s. The list of the tools is {} bytes more, read once.",
        all.len(),
        sum(|went| went.calls),
        sum(|went| went.failed),
        sum(|went| went.bytes),
        took.as_secs_f64(),
        list_bytes(),
    )
}

/// What every client reads of the tools before its first call.
fn list_bytes() -> usize {
    use studio_proto::tools::{INSTRUCTIONS, TOOLS};
    INSTRUCTIONS.len() + TOOLS.iter().map(|tool| tool.name.len() + tool.description.len() + tool.schema.len()).sum::<usize>()
}

fn report(all: &[Went]) -> Value {
    let rows: Vec<Value> = all
        .iter()
        .map(|went| {
            json!({"task": went.name, "done": went.wrong.is_none(), "wrong": went.wrong, "calls": went.calls, "failed": went.failed, "bytes": went.bytes, "seconds": went.took.as_secs_f64()})
        })
        .collect();
    let done = all.iter().filter(|went| went.wrong.is_none()).count();
    json!({"tasks": rows, "done": done, "of": all.len(), "tools_list_bytes": list_bytes()})
}
