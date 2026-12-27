//! `h2studio mcp install`: adds the server to an AI client. It shows the
//! command it will run and what that writes, asks, and lets the client's
//! own command change the client's settings.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::json;

use super::HELP;

/// An AI client whose own command adds a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Client {
    name: &'static str,
    says: &'static str,
    /// The words before the server's command.
    adds: &'static [&'static str],
    /// The file its command writes.
    writes: &'static str,
    /// The words that take it out again.
    removes: &'static str,
}

const CLIENTS: &[Client] = &[
    Client {
        name: "claude",
        says: "Claude Code",
        adds: &["mcp", "add", "--scope", "user", "studio", "--"],
        writes: "~/.claude.json, for every project of yours",
        removes: "claude mcp remove --scope user studio",
    },
    Client {
        name: "codex",
        says: "Codex",
        adds: &["mcp", "add", "studio", "--"],
        writes: "~/.codex/config.toml",
        removes: "codex mcp remove studio",
    },
];

/// What was asked on the command line.
#[derive(Debug, Default, PartialEq)]
struct Asked {
    client: Option<String>,
    yes: bool,
    /// What the server itself is started with.
    server: Vec<String>,
}

fn read(args: &[String]) -> Result<Option<Asked>> {
    let mut asked = Asked::default();
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--client" => asked.client = Some(args.next().context("--client wants a name: claude, codex or other")?.clone()),
            "--yes" => asked.yes = true,
            "--window" | "--headless" => asked.server.push(arg.clone()),
            "--" => {
                asked.server.push(arg.clone());
                asked.server.extend(args.by_ref().cloned());
            }
            other => bail!("unknown argument {other}\n\n{}", HELP.render()),
        }
    }
    Ok(Some(asked))
}

/// The words after the client's name that add the server at `exe`.
fn adding(client: &Client, exe: &str, server: &[String]) -> Vec<String> {
    client.adds.iter().map(|w| (*w).to_owned()).chain([exe.to_owned(), "mcp".to_owned()]).chain(server.iter().cloned()).collect()
}

/// Words as a shell takes them.
fn shell(words: &[String]) -> String {
    let plain = |w: &String| !w.is_empty() && w.chars().all(|c| c.is_ascii_alphanumeric() || "-_./:=,+@".contains(c));
    words.iter().map(|w| if plain(w) { w.clone() } else { format!("'{}'", w.replace('\'', "'\\''")) }).collect::<Vec<_>>().join(" ")
}

/// Whether a program of that name is on the path.
fn there(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(name).is_file() || dir.join(format!("{name}.exe")).is_file()))
}

pub(super) fn run(args: &[String]) -> Result<()> {
    let Some(asked) = read(args)? else {
        print!("{}", HELP.render());
        return Ok(());
    };
    let exe = std::env::current_exe().context("where h2studio is")?;
    let exe = exe.to_str().context("h2studio's path is not text")?;
    let chosen: Vec<&Client> = match asked.client.as_deref() {
        Some("other") => Vec::new(),
        Some(name) => vec![CLIENTS.iter().find(|c| c.name == name).with_context(|| format!("no client {name}: claude, codex or other"))?],
        None => CLIENTS.iter().filter(|c| there(c.name)).collect(),
    };
    if chosen.is_empty() {
        println!("Add this to your AI client's list of MCP servers:\n\n{}", snippet(exe, &asked.server));
        return Ok(());
    }
    for client in chosen {
        add(client, exe, &asked)?;
    }
    Ok(())
}

/// The entry most clients read.
fn snippet(exe: &str, server: &[String]) -> String {
    let args: Vec<&str> = std::iter::once("mcp").chain(server.iter().map(String::as_str)).collect();
    let entry = json!({"mcpServers": {"studio": {"command": exe, "args": args}}});
    serde_json::to_string_pretty(&entry).unwrap_or_default()
}

fn add(client: &Client, exe: &str, asked: &Asked) -> Result<()> {
    let words = adding(client, exe, &asked.server);
    println!("{}: this runs", client.says);
    println!("  {} {}", client.name, shell(&words));
    println!("which writes the server `studio` to {}.", client.writes);
    println!("{} takes it out again.", client.removes);
    if !asked.yes {
        if !std::io::stdin().is_terminal() {
            bail!("nothing was changed: there is nobody here to ask. Run it in a terminal, or with --yes");
        }
        print!("Add it? [y/N] ");
        std::io::stdout().flush()?;
        let mut said = String::new();
        std::io::stdin().read_line(&mut said)?;
        if !matches!(said.trim().to_lowercase().as_str(), "y" | "yes") {
            println!("Nothing was changed.\n");
            return Ok(());
        }
    }
    if !Path::new(exe).is_file() {
        bail!("{exe} is gone: nothing was changed");
    }
    let status = Command::new(client.name).args(&words).status().with_context(|| format!("running {}", client.name))?;
    if !status.success() {
        bail!("{} did not add it ({status})", client.name);
    }
    println!("Added. A session of {} that is open sees it when it is started again.\n", client.says);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn what_is_shown_is_what_is_run() {
        let asked = read(&words("--client claude --headless -- --package mine")).unwrap().unwrap();
        assert_eq!(asked, Asked { client: Some("claude".into()), yes: false, server: words("--headless -- --package mine") });
        let run = adding(&CLIENTS[0], "/Applications/My Studio/h2studio", &asked.server);
        assert_eq!(
            shell(&run),
            "mcp add --scope user studio -- '/Applications/My Studio/h2studio' mcp --headless -- --package mine"
        );
        assert_eq!(shell(&["it's".to_owned()]), "'it'\\''s'");
    }

    #[test]
    fn another_client_gets_an_entry_to_paste() {
        let entry: serde_json::Value = serde_json::from_str(&snippet("/h2studio", &words("--window"))).unwrap();
        assert_eq!(entry["mcpServers"]["studio"], json!({"command": "/h2studio", "args": ["mcp", "--window"]}));
        assert!(read(&words("--clientt claude")).is_err());
        assert!(read(&words("--help")).unwrap().is_none());
    }
}
