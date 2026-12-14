//! A Studio crash releases the file lock. Another window may stop that
//! session only when the receipt and Rush's Incursion list agree.
use super::Config;
use crate::app::chat_session::short_id;
use crate::app::rush_run::{
    Invocation, Runner, find_rush, list_args, path_env, stop_args, system_runner,
};
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

pub(super) struct Lease {
    path: PathBuf,
    file: File,
}

impl Lease {
    pub fn create(dir: &Path, id: &str) -> io::Result<Self> {
        let path = dir.join("rush.id");
        let mut file = File::create_new(&path)?;
        file.try_lock().map_err(io::Error::from)?;
        file.write_all(id.as_bytes())?;
        Ok(Self { path, file })
    }

    pub fn clear(self) {
        drop(self.file);
        let _ = fs::remove_file(self.path);
    }
}

impl Config {
    /// Called once after the window or headless server opens its socket.
    pub fn recover(data: PathBuf) {
        let root = data.join("director").join("incursion");
        if !root.is_dir() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("incursion-cleanup".into())
            .spawn(move || {
                if let Ok(rush) = find_rush() {
                    cleanup(&root, &rush, system_runner());
                }
            });
    }
}

fn cleanup(root: &Path, rush: &Path, run: Runner) {
    let Ok(dirs) = fs::read_dir(root) else { return };
    let mut stale = Vec::new();
    for dir in dirs
        .flatten()
        .filter(|d| d.file_type().is_ok_and(|ty| ty.is_dir()))
    {
        let path = dir.path().join("rush.id");
        let Ok(mut file) = File::options().read(true).write(true).open(&path) else {
            continue;
        };
        if file.try_lock().is_err() {
            continue;
        }
        let mut id = String::new();
        if (&mut file).take(37).read_to_string(&mut id).is_ok()
            && id.len() == 36
            && id.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        {
            stale.push((id, Lease { path, file }));
        }
    }
    if stale.is_empty() {
        return;
    }
    let env = path_env(rush);
    let Ok((true, output)) = run(&Invocation::new(rush, list_args("studio=incursion"), &env))
    else {
        return;
    };
    let Ok(list) = serde_json::from_str::<Value>(&output) else {
        return;
    };
    let Some(rows) = list.as_array().or_else(|| list["sessions"].as_array()) else {
        return;
    };
    for (id, lease) in stale {
        let short = short_id(&id);
        let Some(row) = rows.iter().find(|row| {
            let name = row["id"].as_str().or_else(|| row["sessionId"].as_str());
            name == Some(id.as_str()) || name == Some(short.as_str())
        }) else {
            continue;
        };
        if row["state"] == "stopped"
            || matches!(
                run(&Invocation::new(rush, stop_args(&id), &env)),
                Ok((true, _))
            )
        {
            lease.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn only_unlocked_receipts_with_the_incursion_tag_are_reaped() {
        let root = std::env::temp_dir().join(crate::app::chat_session::new_session_id());
        let make = |name: &str| {
            let dir = root.join(name);
            fs::create_dir_all(&dir).unwrap();
            Lease::create(&dir, &format!("{name}-0000-4000-8000-000000000000")).unwrap()
        };
        let live = make("aaaaaaaa");
        drop(make("bbbbbbbb"));
        drop(make("cccccccc"));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let calls = Arc::clone(&seen);
        cleanup(
            &root,
            Path::new("rush"),
            Arc::new(move |inv| {
                calls.lock().unwrap().push(inv.args.clone());
                Ok((
                    true,
                    r#"[{"id":"aaaaaaaa"},{"id":"bbbbbbbb"},{"id":"dddddddd"}]"#.into(),
                ))
            }),
        );
        assert_eq!(
            *seen.lock().unwrap(),
            [list_args("studio=incursion"), stop_args("bbbbbbbb")]
        );
        assert!(live.path.is_file());
        assert!(root.join("cccccccc/rush.id").is_file());
        assert!(!root.join("bbbbbbbb/rush.id").exists());
        drop(live);
        fs::remove_dir_all(root).unwrap();
    }
}
