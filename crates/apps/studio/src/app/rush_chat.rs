//! The Rush chat's session and the `rush` command lines Studio runs for it
//! (docs/apps/studio/studio-rush-chat.md). Studio starts one Rush session,
//! keeps its id in the workspace (`session.json`, `rush_chat`) and shows it
//! with `rush open <id> --hosted` in a PTY of the Console. Closing the view
//! only ends that `rush open` child: Studio never builds `rush session stop`.

use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};

use super::App;

/// The session's name in Rush's lists.
pub const NAME: &str = "Studio";

/// The tag every Studio chat carries (`rush session list --meta studio=chat`).
pub const META: &str = "studio=chat";

/// The last segments of the agent API methods that only read. The session
/// is told them (`H2_STUDIO_READS`) and that the chat is read-only
/// (`H2_STUDIO_CHAT=read-only`); nothing routes or refuses a write yet.
pub const READ_VERBS: &[&str] = &[
    "methods", "status", "list", "get", "read", "diff", "tree", "objects", "uses", "where_used",
    "state", "log", "result", "history", "search", "find", "docs",
];

/// What the session's agent is pointed at: this window's socket and what
/// it had open when the session started.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Binding {
    /// The socket this window's agent API listens on; `None` with `--no-listen`.
    pub socket: Option<PathBuf>,
    pub data: PathBuf,
    /// The opened source: a disc image, a map file or a folder of maps.
    pub source: Option<PathBuf>,
    pub map: Option<String>,
    pub package: Option<String>,
}

impl Binding {
    /// The `--env` pairs of `rush session start`, in a fixed order.
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = Vec::new();
        if let Some(socket) = &self.socket {
            env.push((studio_proto::ENV.to_owned(), socket.display().to_string()));
        }
        env.push(("H2_DATA".to_owned(), self.data.display().to_string()));
        if let Some(source) = &self.source {
            env.push(("H2_STUDIO_SOURCE".to_owned(), source.display().to_string()));
        }
        if let Some(map) = &self.map {
            env.push(("H2_STUDIO_MAP".to_owned(), map.clone()));
        }
        if let Some(package) = &self.package {
            env.push(("H2_STUDIO_PACKAGE".to_owned(), package.clone()));
        }
        env.push(("H2_STUDIO_CHAT".to_owned(), "read-only".to_owned()));
        let reads: Vec<String> = READ_VERBS.iter().map(|v| format!("*.{v}")).collect();
        env.push(("H2_STUDIO_READS".to_owned(), reads.join(" ")));
        env
    }
}

/// `rush session start`: a new session under `id`, bound by `env`. Never
/// `--resume`: a stored id that Rush still knows opens without a start.
pub fn start_args(id: &str, cwd: &Path, env: &[(String, String)]) -> Vec<String> {
    let mut args: Vec<String> = ["session", "start", "--cwd"].map(str::to_owned).into();
    args.push(cwd.display().to_string());
    args.extend(["--session-id".to_owned(), id.to_owned()]);
    args.extend(["--name".to_owned(), NAME.to_owned()]);
    args.extend(["--meta".to_owned(), META.to_owned()]);
    for (k, v) in env {
        args.push("--env".to_owned());
        args.push(format!("{k}={v}"));
    }
    args.push("--json".to_owned());
    args
}

/// `rush session info`: whether Rush knows the session (exit 0) or not.
pub fn info_args(id: &str) -> Vec<String> {
    ["session", "info", short_id(id).as_str(), "--json"].map(str::to_owned).into()
}

/// `rush open --hosted --bare`: the real Rush view of the one session,
/// with no Rush header: a one-line strip, the agents the session started,
/// the conversation and its box (Rush v0.1.0-beta.41 and later).
pub fn open_args(id: &str) -> Vec<String> {
    ["open", short_id(id).as_str(), "--hosted", "--bare"].map(str::to_owned).into()
}

/// The id `rush open` and `rush session info` take: Rush names a session's
/// folder by the first eight hex digits of its UUID (`rush_host::short_id`).
pub fn short_id(id: &str) -> String {
    id.chars().filter(|&c| c != '-').take(8).collect()
}

/// A random version 4 UUID.
pub fn new_session_id() -> String {
    let mut bytes = [0u8; 16];
    for (i, half) in bytes.chunks_mut(8).enumerate() {
        // RandomState is seeded from the OS's randomness per instance.
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_usize(i);
        if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            h.write_u128(t.as_nanos());
        }
        half.copy_from_slice(&h.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// A UUID in its 8-4-4-4-12 hex form.
pub fn is_uuid(s: &str) -> bool {
    let parts: Vec<&str> = s.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12])
        && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_hexdigit()))
}

impl App {
    /// The stored chat session, if one was started.
    pub fn rush_chat_session(&self) -> Option<&str> {
        self.rush_chat.as_deref()
    }

    pub fn set_rush_chat_session(&mut self, id: Option<String>) {
        self.rush_chat = id;
    }

    /// What a new chat session is bound to.
    pub fn rush_chat_binding(&self) -> Binding {
        Binding {
            socket: self.agent_socket.clone(),
            data: self.data_root(),
            source: self.source().map(|s| s.path().to_owned()),
            map: self.loaded.clone(),
            package: self.opened_package.clone(),
        }
    }

    /// Where a new chat session works: the checkout Studio was built from,
    /// else Studio's working directory.
    pub fn rush_chat_cwd(&self) -> PathBuf {
        self.project_roots()
            .checkout
            .filter(|p| p.is_dir())
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| self.data_root())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    fn binding() -> Binding {
        Binding {
            socket: Some("/tmp/me/studio.sock".into()),
            data: "/data".into(),
            source: Some("/maps/disc.iso".into()),
            map: Some("ascension".into()),
            package: None,
        }
    }

    #[test]
    fn rush_chat_start_args_bind_the_session_to_this_editor() {
        let env = binding().env();
        let args = start_args(ID, Path::new("/repo"), &env);
        let reads = READ_VERBS.iter().map(|v| format!("*.{v}")).collect::<Vec<_>>().join(" ");
        let mut want: Vec<String> = [
            "session", "start", "--cwd", "/repo", "--session-id", ID, "--name", "Studio", "--meta",
            "studio=chat", "--env", "H2_STUDIO=/tmp/me/studio.sock", "--env", "H2_DATA=/data", "--env",
            "H2_STUDIO_SOURCE=/maps/disc.iso", "--env", "H2_STUDIO_MAP=ascension", "--env",
            "H2_STUDIO_CHAT=read-only", "--env",
        ]
        .map(str::to_owned)
        .into();
        want.push(format!("H2_STUDIO_READS={reads}"));
        want.push("--json".to_owned());
        assert_eq!(args, want);
        assert!(!args.iter().any(|a| a == "--resume" || a == "stop"));
    }

    #[test]
    fn rush_chat_env_without_a_socket_names_no_editor() {
        let env = Binding { socket: None, ..binding() }.env();
        assert!(!env.iter().any(|(k, _)| k == "H2_STUDIO"));
        assert!(env.contains(&("H2_STUDIO_CHAT".into(), "read-only".into())));
    }

    #[test]
    fn rush_chat_open_and_info_take_the_short_id() {
        assert_eq!(short_id(ID), "0f1e2d3c");
        assert_eq!(open_args(ID), ["open", "0f1e2d3c", "--hosted", "--bare"]);
        assert_eq!(info_args(ID), ["session", "info", "0f1e2d3c", "--json"]);
    }

    #[test]
    fn rush_chat_new_ids_are_v4_uuids() {
        let a = new_session_id();
        let b = new_session_id();
        assert!(is_uuid(&a), "{a}");
        assert_ne!(a, b);
        assert_eq!(&a[14..15], "4");
        assert!("89ab".contains(&a[19..20]));
        assert!(!is_uuid("nonsense"));
        assert!(!is_uuid("0f1e2d3c-4b5a-4697-8877-66554433221g"));
    }

    #[test]
    fn rush_chat_session_survives_a_restart() {
        let data = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(data.path().to_owned());
        app.set_rush_chat_session(Some(ID.to_owned()));
        app.save_session_snapshot().unwrap();

        let mut next = App::new();
        next.set_data_root(data.path().to_owned());
        next.load_session_snapshot();
        assert_eq!(next.rush_chat_session(), Some(ID));

        // A value that is not a UUID is not opened.
        next.apply_restore(&serde_json::json!({"rush_chat": "../evil"}));
        assert_eq!(next.rush_chat_session(), None);
    }
}

/// The variables an agent's own shell carries (`RUSH_*`, `CLAUDE*`): a
/// Studio started from an agent passes them on, and a `rush` child that
/// sees them takes itself for that agent's and files the chat under it.
/// The chat is the user's own, so its `rush` children never get them.
pub fn inherited_agent_env() -> Vec<String> {
    std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| agent_var(k))
        .collect()
}

fn agent_var(name: &str) -> bool {
    name.starts_with("RUSH_") || name.starts_with("CLAUDE")
}

#[cfg(test)]
mod agent_env_tests {
    #[test]
    fn rush_chat_children_drop_an_agents_variables() {
        for (name, dropped) in [
            ("RUSH_SESSION", true),
            ("CLAUDE_CONFIG_DIR", true),
            ("CLAUDECODE", true),
            ("H2_STUDIO", false),
            ("PATH", false),
        ] {
            assert_eq!(super::agent_var(name), dropped, "{name}");
        }
    }
}
