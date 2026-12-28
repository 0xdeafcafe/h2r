//! The signing picker only reads project team IDs. Xcode owns the accounts.
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct Team {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Default)]
pub struct Inventory {
    pub teams: Vec<Team>,
    pub ios_team: Option<String>,
    pub tvos_team: Option<String>,
    pub note: Option<String>,
}

fn team_id(s: &str) -> Option<String> {
    (s.len() == 10
        && s.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
    .then(|| s.to_owned())
}

// Config.xcconfig includes apple/Local.xcconfig then the platform's
// Local.xcconfig. A later empty or computed assignment also overrides the
// shared value. Leave computed settings to Xcode.
fn configured(text: &str, inherited: Option<String>) -> Option<String> {
    let mut selected = inherited;
    for line in text.lines() {
        let line = line.split_once("//").map_or(line, |(line, _)| line);
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "DEVELOPMENT_TEAM"
        {
            selected = team_id(value.trim().trim_matches('"'));
        }
    }
    selected
}

fn defaults(root: &Path) -> Inventory {
    let read = |platform: &str| {
        let file = root
            .join("ship/platform")
            .join(platform)
            .join("Local.xcconfig");
        if std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() <= 64 * 1024) {
            std::fs::read_to_string(file).unwrap_or_default()
        } else {
            String::new()
        }
    };
    let shared = configured(&read("apple"), None);
    Inventory {
        ios_team: configured(&read("ios"), shared.clone()),
        tvos_team: configured(&read("tvos"), shared),
        ..Inventory::default()
    }
}

pub fn discover(root: &Path) -> Inventory {
    let mut inventory = defaults(root);
    for (name, id) in [("iOS project", &inventory.ios_team), ("Apple TV project", &inventory.tvos_team)] {
        if let Some(id) = id && !inventory.teams.iter().any(|team| &team.id == id) {
            inventory.teams.push(Team { id: id.clone(), name: name.into() });
        }
    }
    inventory
}

// Bounded output for the separate Android command handler.
const FAILED: &str = "Could not read Apple signing identities. Check Xcode or enter a team ID.";
pub(super) const TIMEOUT: &str = "Signing lookup timed out. Retry or enter a team ID.";
type Lookup<T> = Result<T, &'static str>;

/// A tool's standard output, within a deadline and a size: nothing of it
/// reaches a log or an answer, only what a caller parses out of it.
pub(super) fn output(
    program: &str,
    args: &[&str],
    input: Option<&str>,
    until: Instant,
) -> Lookup<String> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    if Instant::now() >= until {
        return Err(TIMEOUT);
    }
    let mut child = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .env("OPENSSL_CONF", "/dev/null")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| FAILED)?;
    let stdin = child.stdin.take().zip(input.map(str::to_owned));
    let stdout = child.stdout.take().expect("piped stdout");
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let read = || -> std::io::Result<String> {
            if let Some((mut pipe, pem)) = stdin {
                pipe.write_all(pem.as_bytes())?;
            }
            std::io::read_to_string(stdout.take(LIMIT + 1))
        };
        let _ = send.send(read());
    });
    let text = match recv.recv_timeout(until.saturating_duration_since(Instant::now())) {
        Ok(Ok(text)) if text.len() as u64 <= LIMIT => text,
        result => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(if result.is_err() { TIMEOUT } else { FAILED });
        }
    };
    // EOF may precede exit. A stalled tool that already closed stdout
    // still has to respect the shared deadline.
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(text)
                } else {
                    Err(FAILED)
                };
            }
            Ok(None) if Instant::now() < until => {
                std::thread::park_timeout(Duration::from_millis(2))
            }
            status => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(if status.is_err() { FAILED } else { TIMEOUT });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_team_overrides_shared_and_unrelated_fields_are_ignored() {
        let root = tempfile::tempdir().unwrap();
        let platforms = root.path().join("ship/platform");
        for platform in ["apple", "ios"] {
            std::fs::create_dir_all(platforms.join(platform)).unwrap();
        }
        std::fs::write(
            platforms.join("apple/Local.xcconfig"),
            "DEVELOPMENT_TEAM = ABCDE12345 // both\nPRIVATE = do-not-copy\n",
        )
        .unwrap();
        std::fs::write(platforms.join("ios/Local.xcconfig"),
            "// DEVELOPMENT_TEAM = IGNORED123\nDEVELOPMENT_TEAM=AAAAA12345\n DEVELOPMENT_TEAM = BLEUE56789\n").unwrap();
        let inv = discover(root.path());
        assert_eq!(inv.teams.len(), 2);
        assert_eq!(inv.ios_team.as_deref(), Some("BLEUE56789"));
        assert_eq!(inv.tvos_team.as_deref(), Some("ABCDE12345"));
        assert!(!format!("{inv:?}").contains("do-not-copy"));
        for invalid in ["", "$(TEAM_ID)", "TOOSHORT", "INVALID-00", "TEAMIDENTIFIER"] {
            assert!(
                configured(&format!("DEVELOPMENT_TEAM={invalid}"), inv.ios_team.clone()).is_none()
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn stalled_tool_times_out_without_returning_its_output() {
        let until = Instant::now() + Duration::from_millis(100);
        let result = output(
            "/bin/sh",
            &["-c", "printf private; exec 1>&-; exec /bin/sleep 5"],
            None,
            until,
        );
        assert_eq!(result, Err(TIMEOUT));
        assert!(Instant::now() < until + Duration::from_secs(2));
    }
}
