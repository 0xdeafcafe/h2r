//! What the Director and the assistant know of Rush, the user's own session
//! manager: which agents it has signed in, its sessions' ids, and the
//! command lines that ask it (docs/apps/studio/assistant.md, "Rush"). The
//! running of them is `app::rush_run`.

use std::hash::{BuildHasher, Hasher};

/// Where Rush installs from.
pub const INSTALL_URL: &str = "https://github.com/0xdeafcafe/rush";

/// An agent Rush can run and sign in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Harness {
    Claude,
    Codex,
}

impl Harness {
    pub const ALL: [Harness; 2] = [Harness::Claude, Harness::Codex];

    /// The name `rush spawn` and `rush session start --agent` take.
    pub fn id(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Codex => "codex",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Harness::Claude => "Claude",
            Harness::Codex => "Codex",
        }
    }

    /// Whether it is signed in, through Rush: `rush spawn claude auth
    /// status --json` or `rush spawn codex login status`.
    pub fn status_args(self) -> Vec<String> {
        let tail: &[&str] = match self {
            Harness::Claude => &["auth", "status", "--json"],
            Harness::Codex => &["login", "status"],
        };
        spawn(self, tail)
    }

    /// Its sign-in, run by Rush in the assistant's PTY: `rush spawn claude auth
    /// login` or `rush spawn codex login`.
    pub fn sign_in_args(self) -> Vec<String> {
        let tail: &[&str] = match self {
            Harness::Claude => &["auth", "login"],
            Harness::Codex => &["login"],
        };
        spawn(self, tail)
    }

    /// Reads a [`Self::status_args`] run: whether it exited 0 and what it
    /// printed. Claude answers JSON with `loggedIn`; Codex prints `Logged
    /// in ...` and exits 0, else `Not logged in` and exits 1. Anything
    /// else (not installed, a parse error) is not signed in.
    pub fn signed_in(self, ok: bool, out: &str) -> bool {
        match self {
            Harness::Claude => {
                let json = match (out.find('{'), out.rfind('}')) {
                    (Some(a), Some(b)) if a < b => &out[a..=b],
                    _ => return false,
                };
                serde_json::from_str::<serde_json::Value>(json)
                    .is_ok_and(|v| v["loggedIn"].as_bool() == Some(true))
            }
            Harness::Codex => ok && out.lines().any(|l| l.trim_start().starts_with("Logged in")),
        }
    }
}

fn spawn(h: Harness, tail: &[&str]) -> Vec<String> {
    let mut args = vec!["spawn".to_owned(), h.id().to_owned()];
    args.extend(tail.iter().map(|s| (*s).to_owned()));
    args
}

/// Which agents Rush has signed in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
    pub claude: bool,
    pub codex: bool,
}

impl Accounts {
    pub fn set(&mut self, h: Harness, signed_in: bool) {
        match h {
            Harness::Claude => self.claude = signed_in,
            Harness::Codex => self.codex = signed_in,
        }
    }

    pub fn any(self) -> bool {
        self.claude || self.codex
    }

    /// The `--agent` a new session names: the one signed in when only one
    /// is; with both, none, and the user's Rush profile picks.
    pub fn agent(self) -> Option<Harness> {
        match (self.claude, self.codex) {
            (true, false) => Some(Harness::Claude),
            (false, true) => Some(Harness::Codex),
            _ => None,
        }
    }
}

/// `rush session info`: whether Rush knows the session (exit 0) or not.
pub fn info_args(id: &str) -> Vec<String> {
    ["session", "info", short_id(id).as_str(), "--json"].map(str::to_owned).into()
}

/// `rush session send <id>`: a message on stdin goes into the assistant's turn
/// under way, or starts one (Studio's "Make with code").
pub fn send_args(id: &str) -> Vec<String> {
    ["session", "send", short_id(id).as_str()].map(str::to_owned).into()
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

/// A child must not pick up a sign-in or a billing key from whoever
/// launched ick. Keep paths such as CODEX_HOME so the CLI can find its
/// own settings. The Assistant adds an explicitly chosen key after this.
pub fn inherited_agent_env() -> Vec<String> {
    std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| agent_var(k))
        .collect()
}

fn agent_var(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name.starts_with("RUSH_")
        || name.starts_with("CLAUDE")
        || name.starts_with("ANTHROPIC_")
        || name.starts_with("OPENAI_")
        || name == "ICK_OPENAI_KEY"
        || (name.starts_with("CODEX_")
            && (name.contains("TOKEN") || name.contains("AUTH") || name.ends_with("_KEY")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "0f1e2d3c-4b5a-4697-8877-665544332211";

    #[test]
    fn sign_in_state_is_read_from_rush() {
        assert_eq!(Harness::Claude.status_args(), ["spawn", "claude", "auth", "status", "--json"]);
        assert_eq!(Harness::Codex.status_args(), ["spawn", "codex", "login", "status"]);
        assert_eq!(Harness::Claude.sign_in_args(), ["spawn", "claude", "auth", "login"]);
        assert_eq!(Harness::Codex.sign_in_args(), ["spawn", "codex", "login"]);

        let claude = Harness::Claude;
        let signed = "{\n  \"loggedIn\": true,\n  \"authMethod\": \"claude.ai\",\n  \"apiProvider\": \"firstParty\"\n}";
        assert!(claude.signed_in(true, signed));
        // Rush's own line before the JSON does not hide it.
        assert!(claude.signed_in(true, &format!("rush: note\n{signed}")));
        assert!(!claude.signed_in(true, r#"{"loggedIn": false}"#));
        assert!(!claude.signed_in(false, "rush: claude isn't installed"));
        assert!(!claude.signed_in(true, "{oops}"));

        let codex = Harness::Codex;
        assert!(codex.signed_in(true, "Logged in using ChatGPT"));
        assert!(!codex.signed_in(false, "rush: Codex isn't signed in, and rush couldn't sign it in\nNot logged in"));
        assert!(!codex.signed_in(true, "Not logged in"));

        let mut accounts = Accounts::default();
        assert!(!accounts.any());
        accounts.set(Harness::Codex, true);
        assert_eq!(accounts.agent(), Some(Harness::Codex));
        accounts.set(Harness::Claude, true);
        assert!(accounts.any());
        assert_eq!(accounts.agent(), None);
    }

    #[test]
    fn sessions_are_named_by_their_short_id() {
        assert_eq!(short_id(ID), "0f1e2d3c");
        assert_eq!(info_args(ID), ["session", "info", "0f1e2d3c", "--json"]);
        assert_eq!(send_args(ID), ["session", "send", "0f1e2d3c"]);
    }

    #[test]
    fn new_ids_are_v4_uuids() {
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
    fn children_drop_an_agents_variables() {
        for (name, dropped) in [
            ("RUSH_SESSION", true),
            ("CLAUDE_CONFIG_DIR", true),
            ("CLAUDECODE", true),
            ("CLAUDE_CODE_OAUTH_TOKEN", true),
            ("ANTHROPIC_API_KEY", true),
            ("Anthropic_Auth_Token", true),
            ("OPENAI_API_KEY", true),
            ("ICK_OPENAI_KEY", true),
            ("CODEX_API_KEY", true),
            ("CODEX_ACCESS_TOKEN", true),
            ("CODEX_HOME", false),
            ("H2_STUDIO", false),
            ("PATH", false),
        ] {
            assert_eq!(agent_var(name), dropped, "{name}");
        }
    }
}
