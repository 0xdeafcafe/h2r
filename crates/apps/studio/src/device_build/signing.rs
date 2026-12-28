//! The teams a build can be signed for: those Xcode has an account of, else
//! those of the signing certificates on this Mac, and the ones the projects
//! name. Only a team's name and ID are taken: no key, password or account
//! name is read out, kept or logged.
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
    if cfg!(target_os = "macos") {
        let until = Instant::now() + Duration::from_secs(8);
        inventory.teams = xcode_teams(until);
        if inventory.teams.is_empty() {
            match certificate_teams(until) {
                Ok(teams) => inventory.teams = teams,
                Err(note) => inventory.note = Some(note.into()),
            }
        }
    }
    for (name, id) in [("iOS project", &inventory.ios_team), ("Apple TV project", &inventory.tvos_team)] {
        if let Some(id) = id && !inventory.teams.iter().any(|team| &team.id == id) {
            inventory.teams.push(Team { id: id.clone(), name: name.into() });
        }
    }
    inventory
}

/// A name to show for a team, or none for one that is an address.
fn team_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name.len() <= 128 && !name.contains('@') && !name.chars().any(char::is_control)).then_some(name)
}

/// The teams of the accounts in Xcode's settings.
fn xcode_teams(until: Instant) -> Vec<Team> {
    for key in ["IDEProvisioningTeamByIdentifier", "IDEProvisioningTeams"] {
        if let Ok(text) = output("/usr/bin/defaults", &["read", "com.apple.dt.Xcode", key], None, until) {
            let teams = parse_xcode(&text);
            if !teams.is_empty() {
                return teams;
            }
        }
    }
    Vec::new()
}

/// The `teamID` and `teamName` of each team `defaults` prints. The accounts
/// they are listed under are passed over.
fn parse_xcode(text: &str) -> Vec<Team> {
    let mut teams = BTreeMap::new();
    let (mut id, mut name) = (None, None);
    for line in text.lines().map(str::trim) {
        if line.starts_with('{') {
            (id, name) = (None, None);
        } else if line.starts_with('}') {
            if let Some(id) = id.take() {
                let name = name.take().unwrap_or_else(|| "Apple Development".to_owned());
                teams.entry(id).or_insert(name);
            }
        } else if let Some((key, value)) = line.trim_end_matches(';').split_once(" = ") {
            let value = unescaped(value.trim().trim_matches('"'));
            match key.trim() {
                "teamID" => id = team_id(&value),
                "teamName" => name = team_name(&value).map(str::to_owned),
                _ => {}
            }
        }
    }
    let mut teams: Vec<_> = teams.into_iter().map(|(id, name)| Team { id, name }).collect();
    teams.sort_by(|a, b| a.name.cmp(&b.name));
    teams
}

/// Text as `defaults` quotes it: `\\U00e9` for a letter outside ASCII.
fn unescaped(text: &str) -> String {
    let (mut units, mut rest) = (Vec::new(), text);
    while let Some(c) = rest.chars().next() {
        let code = rest
            .strip_prefix("\\\\U")
            .or_else(|| rest.strip_prefix("\\U"))
            .and_then(|hex| Some((u16::from_str_radix(hex.get(..4)?, 16).ok()?, &hex[4..])));
        if let Some((unit, after)) = code {
            units.push(unit);
            rest = after;
            continue;
        }
        let escaped = c == '\\' && matches!(rest.as_bytes().get(1), Some(b'"' | b'\\'));
        let from = usize::from(escaped);
        let Some(c) = rest[from..].chars().next() else { break };
        units.extend_from_slice(c.encode_utf16(&mut [0; 2]));
        rest = &rest[from + c.len_utf8()..];
    }
    String::from_utf16_lossy(&units)
}

/// The fingerprints of the development identities a build can be signed with.
fn identities(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|line| {
            let (hash, label) = line.split_once(')')?.1.trim().split_once(char::is_whitespace)?;
            let hex = hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit());
            (hex && label.trim().starts_with("\"Apple Development:")).then(|| hash.to_ascii_uppercase())
        })
        .collect()
}

/// The team of a certificate that is one of `valid`. The ID at the end of an
/// identity's name can be a person's: only the subject's unit is the team.
fn certificate(subject: &str, valid: &BTreeSet<String>) -> Option<Team> {
    let (mut name, mut id, mut ours) = (None, None, false);
    for (key, value) in subject.lines().filter_map(|line| line.trim().split_once('=')) {
        let value = value.trim();
        match key.trim() {
            "OU" if id.is_some() => return None,
            "OU" => id = Some(team_id(value)?),
            "O" => name = team_name(value),
            key if key.eq_ignore_ascii_case("SHA1 Fingerprint") || key.eq_ignore_ascii_case("SHA-1 Fingerprint") => {
                ours = valid.contains(&value.replace(':', "").to_ascii_uppercase());
            }
            _ => {}
        }
    }
    ours.then_some(Team { id: id?, name: name.unwrap_or("Apple Development").to_owned() })
}

/// The teams of the signing certificates on this Mac. A certificate is
/// public; the key beside it is not asked for.
fn certificate_teams(until: Instant) -> Lookup<Vec<Team>> {
    const END: &str = "-----END CERTIFICATE-----";
    let security = |args: &[&str]| output("/usr/bin/security", args, None, until);
    let valid = identities(&security(&["find-identity", "-v", "-p", "codesigning"])?);
    if valid.is_empty() {
        return Ok(Vec::new());
    }
    let pems = security(&["find-certificate", "-a", "-p", "-c", "Apple Development:"])?;
    let mut teams = BTreeMap::new();
    let form = ["x509", "-noout", "-subject", "-nameopt", "sep_multiline,sname,utf8,esc_ctrl", "-fingerprint", "-sha1"];
    for pem in pems.split_inclusive(END).filter(|s| s.ends_with(END)) {
        let subject = output("/usr/bin/openssl", &form, Some(&format!("{pem}\n")), until)?;
        if let Some(team) = certificate(&subject, &valid) {
            teams.entry(team.id.clone()).or_insert(team);
        }
    }
    let mut teams: Vec<_> = teams.into_values().collect();
    teams.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(teams)
}

// Each tool has the one deadline and a bounded output.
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
    fn xcodes_teams_are_read_without_the_accounts_they_are_under() {
        let text = r#"{
    "someone@example.invalid" =     (
                {
            isFreeProvisioningTeam = 0;
            teamID = ABCDE12345;
            teamName = "Caf\\U00e9 Studio";
            teamType = Individual;
        },
                {
            teamID = short;
            teamName = Nobody;
        },
                {
            teamID = ZZZZZ12345;
            teamName = "mail@example.invalid";
        }
    );
}"#;
        let teams = parse_xcode(text);
        let seen: Vec<_> = teams.iter().map(|t| (t.id.as_str(), t.name.as_str())).collect();
        assert_eq!(seen, [("ZZZZZ12345", "Apple Development"), ("ABCDE12345", "Café Studio")]);
        assert!(parse_xcode("{\n}").is_empty());
    }

    #[test]
    fn a_certificate_counts_when_a_build_can_be_signed_with_it() {
        let hash = "ab".repeat(20);
        let fp = ["AB"; 20].join(":");
        let valid = identities(&format!("  1) {hash} \"Apple Development: User (NOTATEAMID)\"\n  2) {} \"Apple Distribution: Other\"\n", "CD".repeat(20)));
        assert_eq!(valid.len(), 1);
        let subject = format!("subject=\n    CN=Apple Development: user@example.invalid (NOTATEAMID)\n    OU=ABCDE12345\n    O=Example Studio\nSHA1 Fingerprint={fp}\n");
        let team = certificate(&subject, &valid).unwrap();
        assert_eq!((team.id.as_str(), team.name.as_str()), ("ABCDE12345", "Example Studio"));
        assert!(certificate(&subject.replace("ABCDE12345", "short"), &valid).is_none());
        assert!(certificate(&subject.replace("AB:", "CD:"), &valid).is_none());
        assert!(certificate(&format!("{subject}    OU=OTHER12345"), &valid).is_none());
        assert_eq!(certificate(&subject.replace("Example Studio", "mail@example.invalid"), &valid).unwrap().name, "Apple Development");
    }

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
