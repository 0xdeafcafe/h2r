use live_proto::sign::{KeyPair, PrivateJwk};
use serde::Deserialize;
use std::sync::{Arc, Mutex};
use std::{
    collections::BTreeSet,
    net::{Ipv4Addr, SocketAddrV4, UdpSocket},
    path::PathBuf,
};

/// One client configuration, supplied explicitly by the host. No environment
/// variables, default account paths or server connections are read here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveConfig {
    pub enabled: bool,
    pub accounts_path: Option<PathBuf>,
    /// The accounts file in memory, for a host with no files (the browser,
    /// docs/runtime/web-runtime/web-runtime.md "The network"): read in place
    /// of `accounts_path` when set, and where an account made or recovered
    /// in game is saved ([`crate::signin`]).
    pub accounts_json: Option<AccountsJson>,
    /// Base URL for all Live service calls. None selects local sign-in only.
    pub server_url: Option<String>,
    /// List [`NEW_ACCOUNT_TAG`] for sign-in beside the accounts, and read a
    /// missing accounts file as none: picking it makes or adds an account
    /// in game ([`crate::signin`]). The app builds
    /// ([`crate::platform::config`]) and the browser set it; they have no
    /// terminal to ask in.
    pub offer_new_account: bool,
}

/// An accounts file held in memory, for a host with no files (the
/// browser). Clones share one file: an account made or recovered in game
/// ([`crate::signin`]) is added to it ([`crate::account_setup::save_in`]),
/// so the next read of the accounts lists it, and the host takes each such
/// entry ([`AccountsJson::take_saved`]) to keep it its own way. It holds
/// private keys, so its Debug shows only its length.
#[derive(Clone, Default)]
pub struct AccountsJson(Arc<Mutex<MemoryFile>>);

#[derive(Default)]
struct MemoryFile {
    bytes: Vec<u8>,
    /// Keyed entries saved since the host last took them, as JSON text.
    saved: Vec<String>,
}

impl AccountsJson {
    /// The file's bytes; empty is an empty file (no accounts).
    pub fn new(bytes: Vec<u8>) -> Self {
        AccountsJson(Arc::new(Mutex::new(MemoryFile {
            bytes,
            saved: Vec::new(),
        })))
    }

    fn file(&self) -> std::sync::MutexGuard<'_, MemoryFile> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The file's bytes now.
    pub fn bytes(&self) -> Vec<u8> {
        self.file().bytes.clone()
    }

    /// Rewrites the file with `edit` (given its bytes, `None` when empty;
    /// answering the new bytes, or `None` to keep them as they are) and,
    /// when it changed, notes `saved` for the host.
    pub(crate) fn edit<E>(
        &self,
        saved: Option<String>,
        edit: impl FnOnce(Option<&[u8]>) -> Result<Option<Vec<u8>>, E>,
    ) -> Result<(), E> {
        let mut file = self.file();
        let current = (!file.bytes.trim_ascii().is_empty()).then_some(&file.bytes[..]);
        if let Some(bytes) = edit(current)? {
            file.bytes = bytes;
            file.saved.extend(saved);
        }
        Ok(())
    }

    /// The keyed entries saved in game since the last call, oldest first:
    /// each an accounts-file entry (`{xuid, gamertag, id, server,
    /// server_id, kid, key}`, the key a private JWK) as JSON text, for the
    /// host to keep as it keeps accounts (the browser's page:
    /// `web/src/state/account.ts`). Never log them: they hold private keys.
    pub fn take_saved(&self) -> Vec<String> {
        std::mem::take(&mut self.file().saved)
    }
}

impl PartialEq for AccountsJson {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.bytes() == other.bytes()
    }
}
impl Eq for AccountsJson {}

impl std::fmt::Debug for AccountsJson {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AccountsJson({} bytes)", self.file().bytes.len())
    }
}

/// The identity listed when [`LiveConfig::offer_new_account`] is set; its
/// xuid is outside the stand-ins' range ([`crate::account_setup::stand_in_xuid`]).
pub const NEW_ACCOUNT_TAG: &str = "New Account";
pub const NEW_ACCOUNT_XUID: u64 = 0x0009_0001_0000_0000;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid dedicated host publication configuration")]
    HostCredential,
    #[error("could not configure the Live HTTP worker")]
    Worker,
    #[error("invalid Live network configuration: {0}")]
    Network(String),
    #[error("reading Live accounts: {0}")]
    Read(#[from] std::io::Error),
    // Never format serde's input/type errors: the file may contain private keys.
    #[error("invalid Live accounts JSON")]
    Json,
    #[error(
        "Live accounts must contain at most 16 distinct nonzero hex XUIDs and 1..15 byte ASCII gamertags"
    )]
    Accounts,
}

#[derive(Deserialize)]
struct StoredAccount {
    xuid: String,
    gamertag: String,
    #[serde(default)]
    key: Option<serde_json::Value>,
    /// The player's identity, listed for sign-in, whose key for this server
    /// is not on this machine yet: picking it asks for a recovery code in
    /// game (docs/live/live.md, "In-game sign-in").
    #[serde(default)]
    needs_code: bool,
    // The host-supplied server_url is authoritative. Ignore server/future fields.
}

#[derive(Clone)]
pub(crate) struct Account {
    pub xuid: u64,
    pub gamertag: String,
    pub key: Option<Arc<KeyPair>>,
    /// Signing in asks for a code first ([`crate::signin`]); no key is
    /// kept for it.
    pub needs_code: bool,
}

impl LiveConfig {
    pub(crate) fn accounts(&self) -> Result<Vec<Account>, ConfigError> {
        if !self.enabled {
            return Ok(Vec::new());
        }
        let mut accounts = match (&self.accounts_json, &self.accounts_path, self.offer_new_account) {
            (Some(json), _, _) => match json.bytes() {
                b if b.trim_ascii().is_empty() => Vec::new(),
                b => parse_accounts(&b)?,
            },
            (None, None, _) => Vec::new(),
            (None, Some(path), offer) => match std::fs::read(path) {
                Ok(json) => parse_accounts(&json)?,
                // The app's first start: no account yet, made in game.
                Err(e) if offer && e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                Err(e) => return Err(e.into()),
            },
        };
        if self.offer_new_account
            && self.server_url.is_some()
            && accounts.len() < 16
            && accounts.iter().all(|a| a.xuid != NEW_ACCOUNT_XUID)
        {
            accounts.push(Account {
                xuid: NEW_ACCOUNT_XUID,
                gamertag: NEW_ACCOUNT_TAG.into(),
                key: None,
                needs_code: true,
            });
        }
        Ok(accounts)
    }

    /// Every usable keyed entry the accounts hold
    /// ([`crate::account_setup::LocalEntry::from_json`]): the in-memory
    /// file's when there is one, else the file's at `accounts_path`; none
    /// with neither or a missing file.
    pub fn local_entries(
        &self,
    ) -> Result<Vec<crate::account_setup::LocalEntry>, crate::account_setup::SetupError> {
        match (&self.accounts_json, &self.accounts_path) {
            (Some(json), _) => crate::account_setup::parse(&json.bytes()),
            (None, Some(path)) => crate::account_setup::load(path),
            (None, None) => Ok(Vec::new()),
        }
    }
}

pub(crate) fn parse_accounts(json: &[u8]) -> Result<Vec<Account>, ConfigError> {
    let stored: Vec<StoredAccount> = serde_json::from_slice(json).map_err(|_| ConfigError::Json)?;
    if stored.len() > 16 {
        return Err(ConfigError::Accounts);
    }
    let mut seen = BTreeSet::new();
    let accounts: Vec<Account> = stored
        .into_iter()
        .map(|s| {
            let hex = s
                .xuid
                .strip_prefix("0x")
                .or_else(|| s.xuid.strip_prefix("0X"))
                .unwrap_or(&s.xuid);
            let xuid =
                (hex.len() <= 16 && !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()))
                    .then(|| u64::from_str_radix(hex, 16).ok())
                    .flatten()
                    .filter(|x| *x != 0)
                    .ok_or(ConfigError::Accounts)?;
            if !seen.insert(xuid)
                || s.gamertag.is_empty()
                || s.gamertag.len() > 15
                || !s
                    .gamertag
                    .bytes()
                    .all(|b| b.is_ascii_graphic() || b == b' ')
            {
                return Err(ConfigError::Accounts);
            }
            Ok(Account {
                xuid,
                gamertag: s.gamertag,
                // A missing/invalid key makes this identity unusable for server
                // logon, while old identity-only files still serve System Link.
                // Never retain or format serde/JWK errors or input values.
                key: s
                    .key
                    .filter(|_| !s.needs_code)
                    .and_then(|v| serde_json::from_value::<PrivateJwk>(v).ok())
                    .and_then(|j| KeyPair::from_private_jwk(&j).ok())
                    .map(Arc::new),
                needs_code: s.needs_code,
            })
        })
        .collect::<Result<_, _>>()?;
    // An identity waiting for a code is listed once, and not beside a
    // signed-in-ready account of the same gamertag.
    let ready: BTreeSet<String> = accounts
        .iter()
        .filter(|a| !a.needs_code && a.key.is_some())
        .map(|a| a.gamertag.to_ascii_lowercase())
        .collect();
    let mut waiting = BTreeSet::new();
    Ok(accounts
        .into_iter()
        .filter(|a| {
            let tag = a.gamertag.to_ascii_lowercase();
            !a.needs_code || (!ready.contains(&tag) && waiting.insert(tag))
        })
        .collect())
}

/// Ask the host routing table for its default-route IPv4 without sending a
/// datagram. With no IPv4 route, an offline host uses loopback. Port 3074 is
/// the default host base for the title's virtual datagram channels.
pub(crate) fn lan_address() -> SocketAddrV4 {
    let ip = (|| {
        let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
        socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
        match socket.local_addr().ok()? {
            std::net::SocketAddr::V4(a) => Some(*a.ip()),
            _ => None,
        }
    })()
    .unwrap_or(Ipv4Addr::LOCALHOST);
    SocketAddrV4::new(ip, 3074)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_only_accounts_ignore_invalid_keys_server_and_future_fields() {
        let accounts = parse_accounts(br#"[{"xuid":"0X00091234567890AB","gamertag":"Player","server":"https://example/base","key":{"d":"private-test-marker","x":"public-test-marker"},"future":[1,2]}]"#).unwrap();
        assert_eq!(accounts[0].xuid, 0x0009_1234_5678_90ab);
        assert_eq!(accounts[0].gamertag, "Player");
        assert!(accounts[0].key.is_none());
    }
    #[test]
    fn identities_waiting_for_a_code_are_listed_once_without_a_key() {
        let key = KeyPair::generate();
        let data = serde_json::json!([
            {"xuid":"0009000000000001", "gamertag":"Ready", "key":key.private_jwk()},
            // The same gamertag ready to sign in: not listed twice.
            {"xuid":"0009000000000002", "gamertag":"ready", "needs_code":true},
            // A key from another server is never used for this one.
            {"xuid":"0009000000000003", "gamertag":"Away", "needs_code":true, "key":key.private_jwk()},
            {"xuid":"0009000000000004", "gamertag":"AWAY", "needs_code":true},
        ]);
        let accounts = parse_accounts(&serde_json::to_vec(&data).unwrap()).unwrap();
        let listed: Vec<_> = accounts
            .iter()
            .map(|a| (a.gamertag.as_str(), a.needs_code, a.key.is_some()))
            .collect();
        assert_eq!(listed, [("Ready", false, true), ("Away", true, false)]);
    }
    /// The browser's accounts come as bytes, read in place of any path; their
    /// Debug shows no key.
    #[test]
    fn accounts_json_is_read_in_place_of_the_file() {
        let key = KeyPair::generate();
        let data = serde_json::json!([{"xuid":"0009000000000001", "gamertag":"Visitor", "key":key.private_jwk()}]);
        let config = LiveConfig {
            enabled: true,
            accounts_path: Some("/nonexistent/live-hle-accounts.json".into()),
            accounts_json: Some(AccountsJson::new(serde_json::to_vec(&data).unwrap())),
            server_url: Some("https://live.example".into()),
            offer_new_account: false,
        };
        let accounts = config.accounts().unwrap();
        assert_eq!((accounts[0].gamertag.as_str(), accounts[0].key.is_some()), ("Visitor", true));
        assert!(!format!("{config:?}").contains("\"d\""), "no key in Debug");
    }
    #[test]
    fn accounts_parse_private_jwks_without_exposing_secrets() {
        let key = KeyPair::generate();
        let data = serde_json::json!([{"xuid":"00091234567890ab", "gamertag":"Player", "key":key.private_jwk(), "server":"https://ignored.example"}]);
        let accounts = parse_accounts(&serde_json::to_vec(&data).unwrap()).unwrap();
        let parsed = accounts[0].key.as_ref().unwrap();
        assert_eq!(parsed.public(), key.public());
        assert!(!format!("{parsed:?}").contains(&key.secret_b64()));
    }
    #[test]
    fn account_errors_never_echo_contents_or_private_key_material() {
        for data in [
            r#"[{"xuid":"0009000011112222","gamertag":{"d":"private-test-marker"},"key":{"d":"private-test-marker"}}]"#,
            r#"[{"xuid":"private-test-marker","gamertag":"Player"}]"#,
            r#"[{"xuid":"1","gamertag":"Player","key":{"d":"private-test-marker"}}"#,
        ] {
            let error = match parse_accounts(data.as_bytes()) {
                Err(e) => e,
                Ok(_) => panic!("invalid fixture"),
            };
            assert!(!format!("{error:?} {error}").contains("private-test-marker"));
        }
    }
    #[test]
    fn accounts_reject_duplicate_zero_malformed_ids_and_invalid_names() {
        for data in [
            r#"[{"xuid":"0","gamertag":"Player"}]"#,
            r#"[{"xuid":"-1","gamertag":"Player"}]"#,
            r#"[{"xuid":"10000000000000000","gamertag":"Player"}]"#,
            r#"[{"xuid":"1","gamertag":""}]"#,
            r#"[{"xuid":"1","gamertag":"sixteenlettersxx"}]"#,
            r#"[{"xuid":"1","gamertag":"bad\u0000name"}]"#,
            r#"[{"xuid":"1","gamertag":"é"}]"#,
            r#"[{"xuid":"1","gamertag":"One"},{"xuid":"0001","gamertag":"Two"}]"#,
        ] {
            assert!(parse_accounts(data.as_bytes()).is_err());
        }
    }
    #[test]
    fn accounts_limit_is_sixteen_and_empty_is_supported() {
        assert!(parse_accounts(b"[]").unwrap().is_empty());
        let mut records = Vec::new();
        for id in 1..=17 {
            records.push(format!(r#"{{"xuid":"{id:x}","gamertag":"Player{id}"}}"#));
        }
        assert!(parse_accounts(format!("[{}]", records[..16].join(",")).as_bytes()).is_ok());
        assert!(parse_accounts(format!("[{}]", records.join(",")).as_bytes()).is_err());
    }
    #[test]
    fn missing_enabled_accounts_file_is_an_error_and_default_is_disabled() {
        assert_eq!(
            LiveConfig::default(),
            LiveConfig {
                accounts_json: None,
                enabled: false,
                accounts_path: None,
                server_url: None,
                offer_new_account: false,
            }
        );
        let config = LiveConfig {
            accounts_json: None,
            enabled: true,
            accounts_path: Some("/nonexistent/live-hle-accounts.json".into()),
            server_url: Some("https://server.example/base".into()),
            offer_new_account: false,
        };
        assert!(matches!(config.accounts(), Err(ConfigError::Read(_))));
    }
    #[test]
    fn the_app_lists_a_new_account_row_and_starts_with_no_file() {
        let config = LiveConfig {
            accounts_json: None,
            enabled: true,
            accounts_path: Some("/nonexistent/live-hle-accounts.json".into()),
            server_url: Some("https://server.example/base".into()),
            offer_new_account: true,
        };
        let accounts = config.accounts().unwrap();
        let listed: Vec<_> = accounts
            .iter()
            .map(|a| (a.xuid, a.gamertag.as_str(), a.needs_code))
            .collect();
        assert_eq!(listed, [(NEW_ACCOUNT_XUID, NEW_ACCOUNT_TAG, true)]);
        // Without a server there is nothing to make an account on.
        let offline = LiveConfig {
            server_url: None,
            ..config.clone()
        };
        assert!(offline.accounts().unwrap().is_empty());
        // A file that is there but bad is still an error.
        let dir = std::env::temp_dir().join(format!("live-hle-new-row-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("accounts.json");
        std::fs::write(&path, b"not json").unwrap();
        let bad = LiveConfig {
            accounts_path: Some(path),
            ..config
        };
        assert!(matches!(bad.accounts(), Err(ConfigError::Json)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
