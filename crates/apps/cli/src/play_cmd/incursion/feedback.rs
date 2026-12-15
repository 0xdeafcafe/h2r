//! Translate the companion's acknowledged action stream into local player votes.
//! The last vote for (run, kind, index, tick, elapsed_ms) supersedes earlier ones.
use serde_json::{Value, json};
use std::fs::OpenOptions;
use std::io::{BufRead, Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

const PREFIX: &[u8] = b"incursion-action ";
const MAX_LINE: u64 = 64 * 1024;

#[derive(Clone, Default)]
pub(super) struct Feedback(Arc<Mutex<Option<Target>>>);

struct Target {
    action: Value,
    label: String,
    saved: Option<bool>,
}

impl Target {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let action: Value = serde_json::from_slice(bytes).ok()?;
        let (pid, time) = action["run"]
            .as_str()?
            .strip_prefix("play-")?
            .split_once('-')?;
        if ![pid, time]
            .iter()
            .all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()))
        {
            return None;
        }
        action["tick"].as_u64()?;
        action["elapsed_ms"].as_u64()?;
        let index = action["index"].as_u64()?;
        let label = match (action["kind"].as_str()?, index) {
            ("canyon", 0) => "starting canyon".to_string(),
            ("reveal", 1..=4) => format!("destination {index}"),
            ("redirect", 1..=4) => format!("redirect at destination {index}"),
            _ => return None,
        };
        Some(Self {
            action,
            label,
            saved: None,
        })
    }

    fn same(&self, other: &Self) -> bool {
        ["run", "kind", "index", "tick", "elapsed_ms"]
            .iter()
            .all(|&k| self.action[k] == other.action[k])
    }
}

impl Feedback {
    pub(super) fn receive(&self, mut reader: impl BufRead, mut logs: impl Write) {
        let mut line = Vec::new();
        let mut start = true;
        loop {
            line.clear();
            match reader.by_ref().take(MAX_LINE).read_until(b'\n', &mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let complete = line.ends_with(b"\n");
            let mut forward = true;
            if start && let Some(bytes) = line.strip_prefix(PREFIX) {
                // Invalid action data makes the previous target unsafe to rate.
                let next = if complete { Target::parse(bytes) } else { None };
                forward = next.is_none();
                let mut latest = self.0.lock().unwrap();
                if !matches!((&*latest, &next), (Some(a), Some(b)) if a.same(b)) {
                    *latest = next;
                }
            }
            if forward {
                let _ = logs.write_all(&line);
            }
            start = complete;
        }
    }

    pub(super) fn vote(&self, root: &Path, like: bool) -> Result<String, String> {
        let mut latest = self.0.lock().unwrap();
        let target = latest.as_mut().ok_or("Waiting for a Director action")?;
        if target.saved != Some(like) {
            let path = root
                .join(target.action["run"].as_str().unwrap())
                .join("feedback.jsonl");
            let time = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(|_| "Cannot timestamp vote")?;
            let row = json!({
                "action":target.action,
                "vote":if like { "like" } else { "dislike" },
                "voted_at_ms":time.as_millis() as u64,
            });
            let line = format!("{row}\n");
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .and_then(|mut file| file.write_all(line.as_bytes()))
                .map_err(|error| {
                    eprintln!(
                        "play: writing Incursion vote to {}: {error}",
                        path.display()
                    );
                    "Could not save Incursion vote"
                })?;
            target.saved = Some(like);
        }
        Ok(format!(
            "{} {}",
            if like { "Liked" } else { "Disliked" },
            target.label
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(run: &str, kind: &str, index: usize, tick: u32) -> String {
        let row = json!({"run":run,"kind":kind,"index":index,"tick":tick,"elapsed_ms":100});
        format!("incursion-action {row}\n")
    }

    #[test]
    fn votes_follow_actions_and_revisions_append_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let run = "play-123-456";
        let dir = root.join(run);
        let feedback = Feedback::default();
        assert!(feedback.vote(root, true).is_err());
        let canyon = event(run, "canyon", 0, 10);
        let input = format!("log\n{canyon}");
        let mut logs = Vec::new();
        feedback.receive(input.as_bytes(), &mut logs);
        assert_eq!(logs, b"log\n");
        assert!(feedback.vote(root, true).is_err());
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(feedback.vote(root, true).unwrap(), "Liked starting canyon");
        feedback.receive(canyon.as_bytes(), &mut logs);
        feedback.vote(root, true).unwrap();
        feedback.vote(root, false).unwrap();
        feedback.receive(event(run, "reveal", 1, 14).as_bytes(), &mut logs);
        assert_eq!(
            feedback.vote(root, false).unwrap(),
            "Disliked destination 1"
        );
        feedback.receive(event(run, "redirect", 1, 19).as_bytes(), &mut logs);
        feedback.vote(root, false).unwrap();
        let saved = std::fs::read_to_string(dir.join("feedback.jsonl")).unwrap();
        let rows: Vec<Value> = saved
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0]["vote"], "like");
        assert_eq!(rows[1]["vote"], "dislike");
        assert_eq!(rows[2]["action"]["kind"], "reveal");
        assert_eq!(rows[3]["action"]["tick"], 19);
    }

    #[test]
    fn invalid_or_truncated_action_disarms_previous_target_and_forwards_output() {
        let receiver = Feedback::default();
        for bad in [
            event("play-1-2/../x", "reveal", 1, 1),
            event("play--2", "reveal", 1, 1),
            event("play-1-2", "proposal", 1, 1),
            event("play-1-2", "reveal", 5, 1),
            event("play-1-2", "reveal", 1, 1).trim().to_owned(),
            format!("incursion-action {}\n", "x".repeat(MAX_LINE as usize)),
        ] {
            let input = format!("{}{bad}", event("play-1-2", "canyon", 0, 1));
            let mut logs = Vec::new();
            receiver.receive(input.as_bytes(), &mut logs);
            assert!(receiver.0.lock().unwrap().is_none());
            assert_eq!(logs, bad.as_bytes());
        }
    }
}
