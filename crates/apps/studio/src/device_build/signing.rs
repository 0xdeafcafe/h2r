//! Read-only Apple signing metadata for the device picker. Run on the
//! background worker. No signing, unlock requests, or private key exports;
//! the Android debug key, which the Devices page copies on request, is
//! [`super::android_key`].
use std::collections::{BTreeMap, BTreeSet};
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
    if !cfg!(target_os = "macos") {
        inventory.note = Some("Use a Mac with Xcode to discover Apple signing teams.".into());
        return inventory;
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    match local_teams(deadline) {
        Ok(teams) if !teams.is_empty() => inventory.teams = teams,
        Ok(_) => inventory.note = Some(
            "No Apple Development teams found. Add a signing account in Xcode or enter a team ID."
                .into(),
        ),
        Err(note) => inventory.note = Some(note.into()),
    }
    inventory
}

// Commands share a single deadline and have bounded output. Neither raw command
// output nor errors from Keychain or OpenSSL enter the inventory or logs.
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

fn identities(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| {
            let (_, item) = line.split_once(')')?;
            let (hash, label) = item.trim().split_once(char::is_whitespace)?;
            (label.trim().starts_with("\"Apple Development:")
                && hash.len() == 40
                && hash.bytes().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_ascii_uppercase())
        })
        .collect()
}

// The suffix in the identity's display name may be a person's ID. Only
// the subject's organizational unit is a team. Match the actual certificate
// fingerprint against valid code-signing identities with a private key.
fn certificate(subject: &str, valid: &BTreeSet<String>) -> Option<Team> {
    let mut name = "Apple Development";
    let mut id = None;
    let mut matched = false;
    for line in subject.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "OU" => {
                if id.is_some() {
                    return None;
                }
                id = Some(team_id(value)?);
            }
            "O" if !value.is_empty()
                && value.len() <= 128
                && !value.contains('@')
                && !value.chars().any(char::is_control) =>
            {
                name = value
            }
            key if key.eq_ignore_ascii_case("SHA1 Fingerprint")
                || key.eq_ignore_ascii_case("SHA-1 Fingerprint") =>
            {
                matched = valid.contains(&value.replace(':', "").to_ascii_uppercase());
            }
            _ => {}
        }
    }
    if !matched {
        return None;
    }
    Some(Team {
        id: id?,
        name: name.to_owned(),
    })
}

fn local_teams(deadline: Instant) -> Lookup<Vec<Team>> {
    let valid = identities(&output(
        "/usr/bin/security",
        &["find-identity", "-v", "-p", "codesigning"],
        None,
        deadline,
    )?);
    if valid.is_empty() {
        return Ok(Vec::new());
    }
    let pems = output(
        "/usr/bin/security",
        &["find-certificate", "-a", "-p", "-c", "Apple Development:"],
        None,
        deadline,
    )?;
    let mut teams = BTreeMap::new();
    const END: &str = "-----END CERTIFICATE-----";
    for pem in pems.split_inclusive(END).filter(|s| s.ends_with(END)) {
        let info = output(
            "/usr/bin/openssl",
            &[
                "x509",
                "-noout",
                "-subject",
                "-nameopt",
                "sep_multiline,sname,utf8,esc_ctrl",
                "-fingerprint",
                "-sha1",
            ],
            Some(&format!("{pem}\n")),
            deadline,
        )?;
        if let Some(team) = certificate(&info, &valid) {
            teams.entry(team.id.clone()).or_insert(team);
        }
    }
    let mut teams: Vec<_> = teams.into_values().collect();
    teams.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(teams)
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
        let inv = defaults(root.path());
        assert_eq!(inv.ios_team.as_deref(), Some("BLEUE56789"));
        assert_eq!(inv.tvos_team.as_deref(), Some("ABCDE12345"));
        assert!(!format!("{inv:?}").contains("do-not-copy"));
        for invalid in ["", "$(TEAM_ID)", "TOOSHORT", "INVALID-00", "TEAMIDENTIFIER"] {
            assert!(
                configured(&format!("DEVELOPMENT_TEAM={invalid}"), inv.ios_team.clone()).is_none()
            );
        }
    }

    #[test]
    fn valid_identity_and_certificate_ou_are_both_required() {
        let hash = "ab".repeat(20);
        let fp = ["AB"; 20].join(":");
        let valid = identities(&format!(
            "  1) {hash} \"Apple Development: User (NOTATEAMID)\"\n  2) {} \"Apple Distribution: Other\"\n  2 valid identities found",
            "CD".repeat(20)
        ));
        assert_eq!(valid.len(), 1);
        let subject = format!(
            "subject=\n    CN=Apple Development: user@example.invalid (NOTATEAMID)\n    OU=ABCDE12345\n    O=Example Studio\nSHA1 Fingerprint={fp}\n"
        );
        let team = certificate(&subject, &valid).unwrap();
        assert_eq!(team.id, "ABCDE12345");
        assert_eq!(team.name, "Example Studio");
        assert!(certificate(&subject.replace("ABCDE12345", "short"), &valid).is_none());
        assert!(certificate(&subject.replace("OU=", "UID="), &valid).is_none());
        assert!(certificate(&subject.replace("AB:", "CD:"), &valid).is_none());
        assert!(certificate(&format!("{subject}    OU=OTHER12345"), &valid).is_none());
        let personal = certificate(
            &subject.replace("Example Studio", "mail@example.invalid"),
            &valid,
        )
        .unwrap();
        assert_eq!(personal.name, "Apple Development");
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
