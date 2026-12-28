//! The Codex link over a fake `codex` script: no test runs a real Codex,
//! reads its credentials or opens a browser.

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::ai::keys::MemKeys;

pub(crate) struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Temp {
        let dir = std::env::temp_dir().join(format!("h2s-codex-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Temp(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A `codex` that answers `--version`, `login status` (signed in or not),
/// `login`, `logout` and `exec` (it writes `out.png` into the `--cd`
/// directory, a PNG signature only).
pub(crate) fn fake_codex(dir: &Path, status: &str) -> PathBuf {
    let path = dir.join("codex");
    let body = format!(
        r#"#!/bin/sh
case "$1" in
  --version) echo "codex-cli 9.9.9" ;;
  login) if [ "$2" = status ]; then {status}; fi ;;
  logout) exit 0 ;;
  exec)
    out=""
    while [ $# -gt 0 ]; do
      if [ "$1" = "--cd" ]; then out="$2"; fi
      shift
    done
    cat >/dev/null
    printf '\211PNG\r\n\032\n' > "$out/out.png"
    echo '{{"type":"thread.started","thread_id":"t1"}}'
    ;;
esac
"#
    );
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

pub(crate) const SIGNED_IN: &str = "echo 'Logged in using ChatGPT'";
pub(crate) const SIGNED_OUT: &str = "echo 'Not logged in'; exit 1";

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !f() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::park_timeout(Duration::from_millis(10));
    }
}

#[test]
fn the_account_kind_is_read_from_the_login_line() {
    assert_eq!(
        parse_account("Logged in using ChatGPT"),
        Some(("chatgpt".to_owned(), "ChatGPT".to_owned()))
    );
    assert_eq!(parse_account("Logged in using an API key").unwrap().0, "api_key");
    assert_eq!(parse_account("Logged in using Something Else").unwrap().0, "other");
    assert_eq!(parse_account("Not logged in"), None);
    assert_eq!(parse_account(""), None);
}

#[test]
fn a_status_line_never_goes_to_the_cache_or_an_agent() {
    let t = Temp::new("private");
    let link = CodexLink::new(fake_codex(&t.0, "echo 'Logged in using an API key - private-details' >&2"));
    let status = link.status(None);
    let json = link.json(&status);
    assert_eq!(json["account"]["label"], "API key");
    assert!(json.get("said").is_none());
    assert!(!json.to_string().contains("private-details"));
    assert!(!format!("{:?}", link.status_cached()).contains("private-details"));
}

#[test]
fn a_missing_codex_says_how_to_install_it() {
    let st = probe(Path::new("/nonexistent/h2-no-codex"));
    assert!(!st.installed && !st.signed_in && !st.ready());
    assert!(st.fix().unwrap().contains("npm install -g @openai/codex"));
    assert_eq!(LinkError::from_status(&st).unwrap().kind, "codex.missing");
}

#[test]
fn signed_in_and_signed_out_are_read_from_the_cli() {
    let t = Temp::new("probe");
    let st = probe(&fake_codex(&t.0, SIGNED_IN));
    assert!(st.installed && st.signed_in && st.ready(), "{st:?}");
    assert_eq!(st.version.as_deref(), Some("codex-cli 9.9.9"));
    assert_eq!(st.account.as_deref(), Some("chatgpt"));
    assert_eq!(st.account_label.as_deref(), Some("ChatGPT"));
    assert!(st.fix().is_none());

    let out = probe(&fake_codex(&t.0, SIGNED_OUT));
    assert!(out.installed && !out.signed_in && !out.ready());
    assert_eq!(out.account, None);
    let e = LinkError::from_status(&out).unwrap();
    assert_eq!(e.kind, "codex.signed_out");
    assert!(e.message.contains("Sign in"), "{}", e.message);
}

#[test]
fn the_model_is_saved_in_studio_settings_and_read_back() {
    let t = Temp::new("model");
    let file = t.0.join("studio").join("codex.json");
    let link = CodexLink::new(PathBuf::from("/nonexistent/h2-no-codex"));
    link.use_settings(file.clone());
    assert_eq!(link.saved_model(), None);
    link.set_model(Some(" gpt-6.2-astra ")).unwrap();
    assert_eq!(link.saved_model().as_deref(), Some("gpt-6.2-astra"));
    assert!(std::fs::read_to_string(&file).unwrap().contains("gpt-6.2-astra"));

    // A new link over the same settings has it.
    let again = CodexLink::new(PathBuf::from("/nonexistent/h2-no-codex"));
    again.use_settings(file.clone());
    assert_eq!(again.model().as_deref(), Some("gpt-6.2-astra"));

    // An empty name is Codex's own default; a bad one is refused and kept out.
    again.set_model(Some("")).unwrap();
    assert_eq!(again.saved_model(), None);
    assert!(again.set_model(Some("--yolo now")).is_err());
    assert!(again.set_model(Some("-x")).is_err());
    assert_eq!(again.saved_model(), None);
}

#[test]
fn sign_in_runs_codex_login_and_the_status_is_read_again() {
    let t = Temp::new("login");
    let link = CodexLink::new(fake_codex(&t.0, SIGNED_OUT));
    assert!(!link.status(None).signed_in);
    let said = link.sign_in().unwrap();
    assert!(said.contains("browser"), "{said}");
    // The fake `codex login` ends at once; the link notices and forgets
    // the old status.
    until("sign-in collected", || !link.signing_in());
    assert!(link.status_cached().is_none());
    // Without Codex there is nothing to sign in to.
    let none = CodexLink::new(PathBuf::from("/nonexistent/h2-no-codex"));
    assert_eq!(none.sign_in().unwrap_err().kind, "codex.missing");
    assert_eq!(none.sign_out().unwrap_err().kind, "codex.missing");
}

#[test]
fn sign_out_runs_codex_logout() {
    let t = Temp::new("logout");
    let link = CodexLink::new(fake_codex(&t.0, SIGNED_IN));
    let st = link.sign_out().unwrap();
    // The fake's status line is fixed: what matters is that the status was
    // read again and the call succeeded.
    assert!(st.installed);
    assert!(link.status_cached().is_some());
}

#[test]
fn status_is_cached_until_it_is_stale_or_forced() {
    let t = Temp::new("cache");
    let link = CodexLink::new(fake_codex(&t.0, SIGNED_IN));
    assert!(link.status_cached().is_none());
    assert!(link.status(Some(STALE)).signed_in);
    // Another program now: a cached read does not see it, a forced one does.
    std::fs::write(
        t.0.join("codex"),
        "#!/bin/sh\ncase \"$1\" in --version) echo codex-cli 1;; login) echo 'Not logged in'; exit 1;; esac\n",
    )
    .unwrap();
    assert!(link.status(Some(STALE)).signed_in);
    assert!(!link.status(None).signed_in);
}

#[test]
fn the_ai_provider_makes_a_picture_through_the_link() {
    let t = Temp::new("provider");
    let link = Arc::new(CodexLink::new(fake_codex(&t.0, SIGNED_IN)));
    link.set_model(Some("gpt-6.2-astra")).unwrap();
    let hub = crate::ai::Hub::new();
    hub.set_root(t.0.join("ai"));
    hub.set_keys(Arc::new(MemKeys::default()));
    hub.add_provider(Arc::new(CodexProvider { link }));
    let id = hub.submit(Request::new(Kind::Image, "codex", "a round blue badge"), false).unwrap();
    assert!(hub.wait(id, Duration::from_secs(30)));
    let job = hub.job(id).unwrap();
    assert_eq!(job.state.name(), "done", "{:?}", job.error);
    assert_eq!(job.outputs.len(), 1);
    assert_eq!(job.model, "gpt-6.2-astra");
    assert_eq!(job.cost_usd, 0.0);
}

#[test]
fn a_signed_out_codex_fails_a_job_with_the_fix() {
    let t = Temp::new("provider-out");
    let link = Arc::new(CodexLink::new(fake_codex(&t.0, SIGNED_OUT)));
    let hub = crate::ai::Hub::new();
    hub.set_root(t.0.join("ai"));
    hub.set_keys(Arc::new(MemKeys::default()));
    hub.add_provider(Arc::new(CodexProvider { link }));
    let id = hub.submit(Request::new(Kind::Image, "codex", "x"), false).unwrap();
    assert!(hub.wait(id, Duration::from_secs(30)));
    let job = hub.job(id).unwrap();
    assert_eq!(job.state.name(), "failed");
    let why = job.error.clone().unwrap().1;
    assert!(why.contains("Codex is signed out") && why.contains("codex login"), "{why}");
}
