//! Studio's Live account (docs/apps/studio/agent-api/agent-api.md, "Live account"): sign in to the
//! h2 Live service with a gamertag and a sign-in code, the flow of the
//! dashboard, and upload a Forge map variant to the signed-in account
//! (docs/extensions/forge/forge-map-variants-files.md, "Live").
//!
//! The sign-in code makes this machine a device of the account: a new key
//! (`live_hle::account_setup::recover`) whose private half is kept in the
//! macOS Keychain ([`Keychain`]) and nowhere else: never a file, a log, an
//! error or an API answer. Each request is signed with a short token made
//! from that key. Sign out forgets it.
//!
//! Live also says whether the account is one of its admins
//! (docs/live/live-server/admin/live-admin.md, "1. The admin role"): read at
//! sign-in, and once a run for a sign-in kept from an earlier one. Only an
//! admin sees the Live menu's **Playlists...** and calls `playlist.*`.
//!
//! The network sits behind [`LiveClient`] and the Keychain behind
//! [`Vault`], so tests run with neither.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use forge_doc::ForgeDoc;
use live_hle::account_setup::{self, LocalEntry};
use live_proto::map_variants::{MAX_DOCUMENT, MAX_PREVIEW};
use live_proto::packages::{PackageAnswer, PackageId, PackageSummary, Words};
use serde_json::{Value, json};

use super::App;
use super::package_share::{Part, Says, named, newer_words};

mod send;
pub use send::{PLAYLISTS_MOVED, Publish, Published, Replaced, Served};

/// The Keychain service and account the sign-in is kept under.
pub const SERVICE: &str = "h2-studio-live";

/// [`App::playlists_refusal`]'s words.
pub const PLAYLISTS_NOT_ADMIN: &str = "Playlists are a Live admin's tool: sign in to Live as an admin (the Live menu)";
#[cfg(target_os = "macos")]
const ACCOUNT: &str = "sign-in";
/// How long one request may take.
const TIMEOUT: Duration = Duration::from_secs(20);

/// What a published variant answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uploaded {
    pub id: String,
    pub name: String,
    /// Whether this upload published it (else it was there already).
    pub created: bool,
}

/// Live as Studio calls it.
pub trait LiveClient: Send + Sync {
    /// Signs in with the account's current sign-in code.
    fn sign_in(&self, server: &str, gamertag: &str, code: &str) -> Result<LocalEntry, String>;
    /// Whether the signed-in account is one of Live's admins: the `admin`
    /// of its account read (`GET /v1/accounts/{gamertag}`).
    fn is_admin(&self, entry: &LocalEntry) -> Result<bool, String>;
    /// Puts a document, and a preview picture when there is one, in the
    /// signed-in account's list.
    fn upload(
        &self,
        entry: &LocalEntry,
        document: &str,
        preview: Option<&[u8]>,
    ) -> Result<Uploaded, String>;
    /// Publishes a package: its files, then the document that names them.
    /// `sent` counts the files as they go.
    fn publish(&self, _: &LocalEntry, _: &Publish, _sent: &AtomicUsize) -> Result<Published, String> {
        Err(UNREACHED.into())
    }
    /// Has package `id`, which `entry` published, say `words` of itself.
    /// `picture` is the bytes of the words' picture when Live has another.
    /// `sent` counts it once it is there.
    fn reword(
        &self,
        _: &LocalEntry,
        _: &PackageId,
        _: &Words,
        _picture: Option<&[u8]>,
        _sent: &AtomicUsize,
    ) -> Result<(), String> {
        Err(UNREACHED.into())
    }
    /// Every package on Live.
    fn packages(&self, _: &LocalEntry) -> Result<Vec<PackageSummary>, String> {
        Err(UNREACHED.into())
    }
    /// One package on Live in full; `None` when Live does not have it.
    fn package(&self, _: &LocalEntry, _: &PackageId) -> Result<Option<PackageAnswer>, String> {
        Err(UNREACHED.into())
    }
    /// The playlists Live serves.
    fn playlists(&self, _: &LocalEntry) -> Result<Served, String> {
        Err(UNREACHED.into())
    }
    /// Serves `next` in place of the playlists whose hash is `seen`.
    fn replace_playlists(&self, _: &LocalEntry, _seen: &str, _next: &Served) -> Result<Replaced, String> {
        Err(UNREACHED.into())
    }
}

/// What a request says when nothing answers.
const UNREACHED: &str = "Can't reach Live";

/// Where the sign-in is kept between runs.
pub trait Vault: Send + Sync {
    fn get(&self) -> Option<String>;
    fn set(&self, value: &str) -> Result<(), String>;
    fn clear(&self) -> Result<(), String>;
}

// ---------- the Keychain ----------

/// The login Keychain, through `/usr/bin/security`. A value never goes on
/// the command line (a process list would show it): `security -i` reads
/// its command from stdin.
pub struct Keychain;

#[cfg(target_os = "macos")]
impl Vault for Keychain {
    fn get(&self) -> Option<String> {
        use std::process::{Command, Stdio};
        let out = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", SERVICE, "-a", ACCOUNT, "-w"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = std::str::from_utf8(&out.stdout).ok()?.trim();
        (out.status.success() && !text.is_empty() && text.bytes().all(|b| b.is_ascii_graphic()))
            .then(|| text.to_owned())
    }

    fn set(&self, value: &str) -> Result<(), String> {
        use std::io::Write;
        use std::process::{Command, Stdio};
        // The value is base64url, which needs no quoting.
        if !value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
            return Err("the sign-in is not a value the Keychain keeps".into());
        }
        let keychain = || "Could not keep the sign-in in the Keychain".to_owned();
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| keychain())?;
        let sent = child.stdin.take().is_some_and(|mut stdin| {
            writeln!(
                stdin,
                "add-generic-password -U -s {SERVICE} -a {ACCOUNT} -w {value}"
            )
            .is_ok()
        });
        let done = child.wait().is_ok();
        // The command's own status says nothing in interactive mode: read it back.
        if sent && done && self.get().as_deref() == Some(value) {
            Ok(())
        } else {
            Err(keychain())
        }
    }

    fn clear(&self) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let status = Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-s", SERVICE, "-a", ACCOUNT])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|_| "Could not reach the Keychain".to_owned())?;
        // Nothing to delete is as good as deleted.
        if status.success() || self.get().is_none() {
            Ok(())
        } else {
            Err("Could not remove the sign-in from the Keychain".into())
        }
    }
}

/// Windows Credential Manager, the credential `h2-studio-live`.
#[cfg(windows)]
impl Vault for Keychain {
    fn get(&self) -> Option<String> {
        crate::os::Secrets::get(SERVICE).ok()?
    }
    fn set(&self, value: &str) -> Result<(), String> {
        crate::os::Secrets::set(SERVICE, value)
            .map_err(|e| format!("Could not keep the sign-in in Windows Credential Manager: {e}"))
    }
    fn clear(&self) -> Result<(), String> {
        crate::os::Secrets::clear(SERVICE)
            .map_err(|e| format!("Could not remove the sign-in from Windows Credential Manager: {e}"))
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
impl Vault for Keychain {
    fn get(&self) -> Option<String> {
        None
    }
    fn set(&self, _: &str) -> Result<(), String> {
        Err("ick keeps the sign-in in the macOS Keychain or Windows Credential Manager, and this machine has neither".into())
    }
    fn clear(&self) -> Result<(), String> {
        Ok(())
    }
}

/// A vault in memory, for tests.
#[derive(Default)]
pub struct MemoryVault(Mutex<Option<String>>);

impl Vault for MemoryVault {
    fn get(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
    fn set(&self, value: &str) -> Result<(), String> {
        *self.0.lock().unwrap() = Some(value.to_owned());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

fn encode(entry: &LocalEntry) -> String {
    URL_SAFE_NO_PAD.encode(serde_json::to_vec(&entry.to_json()).unwrap_or_default())
}

fn decode(text: &str) -> Option<LocalEntry> {
    let bytes = URL_SAFE_NO_PAD.decode(text.trim()).ok()?;
    LocalEntry::from_json(&serde_json::from_slice::<Value>(&bytes).ok()?)
}

// ---------- the real client ----------

/// Live over HTTP.
pub struct Http;

/// A refusal as one line: the server's `message`, else its status.
fn refusal(e: ureq::Error) -> String {
    match e {
        ureq::Error::Status(status, r) => {
            let text = r.into_string().unwrap_or_default();
            let message = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let line = message.lines().next().unwrap_or("").trim().to_owned();
            match (status, line.is_empty()) {
                (401, _) => "Live did not accept the sign-in: sign in again".into(),
                (_, false) => format!("Live refused: {line}"),
                (_, true) => format!("Live refused ({status})"),
            }
        }
        ureq::Error::Transport(_) => "Can't reach Live".into(),
    }
}

/// Seconds since the Unix epoch, for a token's `iat`.
fn now_s() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A gamertag as one URL path segment (a gamertag may hold a space).
fn path_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

impl LiveClient for Http {
    fn sign_in(&self, server: &str, gamertag: &str, code: &str) -> Result<LocalEntry, String> {
        account_setup::recover(server, gamertag, code).map_err(|e| e.to_string())
    }

    fn is_admin(&self, entry: &LocalEntry) -> Result<bool, String> {
        let (api, server_id) = account_setup::discover(&entry.server).map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).redirects(0).build();
        let token = live_proto::sign::issue_token(
            &entry.key,
            &entry.id,
            &server_id,
            live_proto::lxm::READ,
            now_s(),
        );
        let reply = agent
            .get(&format!("{api}/accounts/{}", path_segment(&entry.gamertag)))
            .set("authorization", &format!("Bearer {token}"))
            .call()
            .map_err(refusal)?;
        let v: Value = reply
            .into_string()
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or_else(|| "Live answered something unreadable".to_owned())?;
        Ok(v["admin"].as_bool() == Some(true))
    }

    fn upload(
        &self,
        entry: &LocalEntry,
        document: &str,
        preview: Option<&[u8]>,
    ) -> Result<Uploaded, String> {
        let (api, server_id) = account_setup::discover(&entry.server).map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new().timeout(TIMEOUT).redirects(0).build();
        let now = now_s();
        let bearer = || {
            let token = live_proto::sign::issue_token(
                &entry.key,
                &entry.id,
                &server_id,
                live_proto::lxm::CONTENT_WRITE,
                now,
            );
            format!("Bearer {token}")
        };
        let mut body = json!({ "document": document });
        if let Some(bytes) = preview {
            let hash = content_hash::Sha256::of(bytes).to_string();
            agent
                .put(&format!("{api}/content/{hash}"))
                .set("authorization", &bearer())
                .set("content-type", "application/octet-stream")
                .send_bytes(bytes)
                .map_err(refusal)?;
            body["preview"] = json!(hash);
        }
        let reply = agent
            .post(&format!("{api}/map-variants"))
            .set("authorization", &bearer())
            .set("content-type", "application/json")
            .send_string(&body.to_string())
            .map_err(refusal)?;
        let created = reply.status() == 201;
        let v: Value = reply
            .into_string()
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .ok_or_else(|| "Live answered something unreadable".to_owned())?;
        Ok(Uploaded {
            id: v["id"].as_str().unwrap_or_default().to_owned(),
            name: v["name"].as_str().unwrap_or_default().to_owned(),
            created,
        })
    }

    fn publish(&self, entry: &LocalEntry, p: &Publish, sent: &AtomicUsize) -> Result<Published, String> {
        send::publish(entry, p, sent)
    }

    fn reword(
        &self,
        entry: &LocalEntry,
        id: &PackageId,
        words: &Words,
        picture: Option<&[u8]>,
        sent: &AtomicUsize,
    ) -> Result<(), String> {
        send::reword(entry, id, words, picture, sent)
    }

    fn packages(&self, entry: &LocalEntry) -> Result<Vec<PackageSummary>, String> {
        send::list(entry)
    }

    fn package(&self, entry: &LocalEntry, id: &PackageId) -> Result<Option<PackageAnswer>, String> {
        send::one(entry, id)
    }

    fn playlists(&self, entry: &LocalEntry) -> Result<Served, String> {
        send::playlists(entry)
    }

    fn replace_playlists(&self, entry: &LocalEntry, seen: &str, next: &Served) -> Result<Replaced, String> {
        send::replace_playlists(entry, seen, next)
    }
}

/// The client tests start with: Live is never reached.
pub struct Offline;

impl LiveClient for Offline {
    fn sign_in(&self, _: &str, _: &str, _: &str) -> Result<LocalEntry, String> {
        Err("Can't reach Live".into())
    }
    fn is_admin(&self, _: &LocalEntry) -> Result<bool, String> {
        Err("Can't reach Live".into())
    }
    fn upload(&self, _: &LocalEntry, _: &str, _: Option<&[u8]>) -> Result<Uploaded, String> {
        Err("Can't reach Live".into())
    }
}

// ---------- the session ----------

enum Done {
    /// The account, and whether Live counts it an admin.
    SignedIn(Result<(LocalEntry, bool), String>),
    Uploaded(Result<Uploaded, String>),
    /// The package's id here, and Live's answer.
    Published(String, Result<Published, String>),
}

/// A package on its way to Live.
pub struct Sending {
    /// Its id here.
    pub id: String,
    pub files: usize,
    /// Whether only its words and picture go.
    pub words: bool,
    sent: Arc<AtomicUsize>,
}

impl Sending {
    /// How many of its files Live has.
    pub fn sent(&self) -> usize {
        self.sent.load(Ordering::Relaxed).min(self.files)
    }
}

/// Whether the signed-in account is one of Live's admins. A read Live
/// could not answer counts as not an admin.
enum Admin {
    /// Not asked: signed out, or the vault not read yet.
    Unread,
    /// Asked on a thread, for a sign-in kept from an earlier run.
    Reading(mpsc::Receiver<bool>),
    Read(bool),
}

/// Signs in, then asks whether the account is an admin.
fn sign_in_with(
    client: &dyn LiveClient,
    server: &str,
    gamertag: &str,
    code: &str,
) -> Result<(LocalEntry, bool), String> {
    let entry = client.sign_in(server, gamertag, code)?;
    let admin = client.is_admin(&entry).unwrap_or(false);
    Ok((entry, admin))
}

/// What Live has of packages.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    /// Every package it lists.
    pub items: Vec<PackageSummary>,
    /// The package looked at when the list was read, by its id on Live.
    looked: Option<PackageId>,
    /// What Live's own copy of that one says of itself. `None` when the
    /// account has not shared it.
    says: Option<Says>,
}

impl Listed {
    fn has(&self, id: &PackageId, who: &LocalEntry) -> bool {
        self.items.iter().any(|p| p.id == *id && p.publisher.xuid == who.xuid)
    }

    /// What Live's copy of package `id` says of itself, when it was read.
    pub fn says_of(&self, id: &PackageId) -> Option<&Says> {
        self.says.as_ref().filter(|_| self.looked.as_ref() == Some(id))
    }
}

/// Reads what Live lists, and what its copy of `looked` says of itself when
/// `entry` shared that. The list leaves out the picture.
fn listed(client: &dyn LiveClient, entry: &LocalEntry, looked: Option<PackageId>) -> Result<Listed, String> {
    let mut live = Listed { items: client.packages(entry)?, looked, says: None };
    if let Some(id) = looked.filter(|id| live.has(id, entry)) {
        live.says = client.package(entry, &id)?.map(|had| Says::of(&had.manifest, &had.lock));
    }
    Ok(live)
}

/// The parts of what `p` says that are newer than Live's copy of the same
/// contents, and that copy's name. `None` when `entry` has not shared them.
fn newer_than_live(
    client: &dyn LiveClient,
    entry: &LocalEntry,
    p: &Publish,
    id: &PackageId,
) -> Result<Option<(Vec<Part>, String)>, String> {
    let had = client.package(entry, id)?.filter(|had| had.package.publisher.xuid == entry.xuid);
    let here = Says::of(&p.document.manifest, &p.document.lock);
    Ok(had.map(|had| (here.other_than(&Says::of(&had.manifest, &had.lock)), had.package.name)))
}

/// [`share`] or [`reword`].
type SendIt = fn(&dyn LiveClient, &LocalEntry, &Publish, &AtomicUsize) -> Result<Published, String>;

/// Publishes `p` unless the account shared the same contents already: then
/// nothing is sent, and other words here than there are refused. Those are
/// [`reword`]'s.
fn share(client: &dyn LiveClient, entry: &LocalEntry, p: &Publish, sent: &AtomicUsize) -> Result<Published, String> {
    let id = p.document.id().map_err(|e| e.to_string())?;
    let Some((newer, name)) = newer_than_live(client, entry, p, &id)? else {
        return client.publish(entry, p, sent);
    };
    if !newer.is_empty() {
        return Err(newer_words(&newer));
    }
    sent.store(p.files.len(), Ordering::Relaxed);
    Ok(Published { package_id: id.to_string(), name, created: false, words: Vec::new() })
}

/// Sends the title, description and picture of `p` that are newer here than
/// on Live: the words as one document, and the picture's file when that is
/// one of them. Nothing goes when none is.
fn reword(client: &dyn LiveClient, entry: &LocalEntry, p: &Publish, sent: &AtomicUsize) -> Result<Published, String> {
    let id = p.document.id().map_err(|e| e.to_string())?;
    let Some((mut newer, name)) = newer_than_live(client, entry, p, &id)? else {
        return Err("Live does not have it as it is here. Share it to send what is in it too.".into());
    };
    newer.retain(|part| part.goes());
    if newer.is_empty() {
        return Ok(Published { package_id: id.to_string(), name, created: false, words: newer });
    }
    let words = p.document.words();
    let picture = words.picture.as_ref().filter(|_| newer.contains(&Part::Picture));
    let bytes = match picture {
        Some(picture) => match p.files.iter().find(|(file, _)| *file == picture.file) {
            Some((_, bytes)) => Some(bytes.as_slice()),
            None => return Err(format!("{} is not in the package", picture.file)),
        },
        None => None,
    };
    client.reword(entry, &id, &words, bytes, sent)?;
    Ok(Published { package_id: id.to_string(), name: words.name, created: false, words: newer })
}

/// How a share that Live took is told.
fn landed(p: &Published) -> String {
    if !p.words.is_empty() {
        format!("Live has the new {} of {}", named(&p.words), p.name)
    } else if p.created {
        format!("{} is on Live", p.name)
    } else {
        format!("{} is on Live already, with nothing new in it", p.name)
    }
}

/// The signed-in account, and the one request in flight.
pub struct LiveAccount {
    vault: Arc<dyn Vault>,
    client: Arc<dyn LiveClient>,
    entry: Option<LocalEntry>,
    admin: Admin,
    /// Whether the vault has been read.
    loaded: bool,
    job: Option<mpsc::Receiver<Done>>,
    /// The package the request in flight is sharing.
    pub sending: Option<Sending>,
    /// How the last share of a package went, by its id here.
    pub shared: Option<(String, Result<Published, String>)>,
    /// What Live lists of packages, or why it could not be read. `None`
    /// until asked.
    pub packages: Option<Result<Listed, String>>,
    listing: Option<mpsc::Receiver<Result<Listed, String>>>,
    /// What the last request said, for the window's one line.
    pub note: Option<Result<String, String>>,
    /// The bar's Live menu: the sign-in boxes, and a request to open it
    /// (the Forge window's **Sign in to Live**).
    pub gamertag_draft: String,
    pub code_draft: String,
    pub open_menu: bool,
    /// The picture the Forge window's **Preview** rendered, which
    /// **Upload to Live** sends.
    pub preview: Option<std::path::PathBuf>,
}

impl Default for LiveAccount {
    /// The Keychain and Live; under test, a vault in memory and no Live.
    fn default() -> Self {
        let vault: Arc<dyn Vault> =
            if cfg!(test) { Arc::new(MemoryVault::default()) } else { Arc::new(Keychain) };
        let client: Arc<dyn LiveClient> = if cfg!(test) { Arc::new(Offline) } else { Arc::new(Http) };
        Self::with(vault, client)
    }
}

impl LiveAccount {
    pub fn with(vault: Arc<dyn Vault>, client: Arc<dyn LiveClient>) -> Self {
        LiveAccount { vault, client, entry: None, admin: Admin::Unread, loaded: false, job: None, sending: None, shared: None, packages: None, listing: None, note: None, gamertag_draft: String::new(), code_draft: String::new(), open_menu: false, preview: None }
    }

    /// Reads the Keychain once, when the sign-in is first asked about, and
    /// asks Live on a thread whether a kept sign-in is an admin.
    fn load(&mut self) {
        if !self.loaded {
            self.loaded = true;
            self.entry = self.vault.get().and_then(|v| decode(&v));
            if let Some(entry) = self.entry.clone() {
                let (client, (tx, rx)) = (self.client.clone(), mpsc::channel());
                self.admin = Admin::Reading(rx);
                std::thread::spawn(move || {
                    let _ = tx.send(client.is_admin(&entry).unwrap_or(false));
                });
            }
        }
    }

    /// The signed-in account.
    pub fn entry(&mut self) -> Option<&LocalEntry> {
        self.load();
        self.entry.as_ref()
    }

    /// The signed-in account as last read, without reading the vault.
    pub fn entry_ref(&self) -> Option<&LocalEntry> {
        self.entry.as_ref()
    }

    pub fn gamertag(&mut self) -> Option<String> {
        self.entry().map(|e| e.gamertag.clone())
    }

    /// Whether the signed-in account is one of Live's admins, as Live last
    /// said; false when signed out or not yet answered.
    pub fn is_admin(&self) -> bool {
        self.entry.is_some() && matches!(self.admin, Admin::Read(true))
    }

    /// [`Self::is_admin`] for a call that may wait: reads the vault, and
    /// waits for Live's answer when it is still being asked.
    pub fn admin_now(&mut self) -> bool {
        self.load();
        let answer = match &self.admin {
            Admin::Reading(rx) => rx.recv_timeout(TIMEOUT),
            Admin::Unread | Admin::Read(_) => return self.is_admin(),
        };
        match answer {
            Ok(admin) => self.admin = Admin::Read(admin),
            Err(mpsc::RecvTimeoutError::Timeout) => return false,
            Err(mpsc::RecvTimeoutError::Disconnected) => self.admin = Admin::Read(false),
        }
        self.is_admin()
    }

    /// Takes Live's answer to the admin read once it has come.
    fn poll_admin(&mut self) {
        let answer = match &self.admin {
            Admin::Reading(rx) => rx.try_recv(),
            Admin::Unread | Admin::Read(_) => return,
        };
        match answer {
            Ok(admin) => self.admin = Admin::Read(admin),
            Err(mpsc::TryRecvError::Empty) => {}
            Err(mpsc::TryRecvError::Disconnected) => self.admin = Admin::Read(false),
        }
    }

    pub fn busy(&self) -> bool {
        self.job.is_some()
    }

    fn keep(&mut self, entry: LocalEntry, admin: bool) -> Result<(), String> {
        self.vault.set(&encode(&entry))?;
        self.loaded = true;
        self.entry = Some(entry);
        self.admin = Admin::Read(admin);
        self.forget_shares();
        Ok(())
    }

    /// Another account has shared other packages.
    fn forget_shares(&mut self) {
        self.packages = None;
        self.listing = None;
        self.shared = None;
    }

    /// Forgets the sign-in, here and in the Keychain.
    pub fn sign_out(&mut self) -> Result<(), String> {
        self.vault.clear()?;
        self.loaded = true;
        self.entry = None;
        self.admin = Admin::Unread;
        self.forget_shares();
        Ok(())
    }

    fn check_sign_in(&self, gamertag: &str, code: &str) -> Result<(), String> {
        if self.job.is_some() {
            return Err("Live is busy with the last request".into());
        }
        if live_proto::Gamertag::new(gamertag.trim()).is_err() {
            return Err("That gamertag can't be used".into());
        }
        if live_proto::recovery::parse_code(code).is_none() {
            return Err("The sign-in code is 6 digits".into());
        }
        Ok(())
    }

    /// Signs in and waits for the answer.
    pub fn sign_in(&mut self, gamertag: &str, code: &str, server: &str) -> Result<(), String> {
        self.check_sign_in(gamertag, code)?;
        let (entry, admin) = sign_in_with(&*self.client, server, gamertag.trim(), code.trim())?;
        self.keep(entry, admin)
    }

    /// Signs in on a thread; [`Self::poll`] finishes it.
    pub fn start_sign_in(&mut self, gamertag: &str, code: &str, server: &str) -> Result<(), String> {
        self.check_sign_in(gamertag, code)?;
        let (client, tx) = (self.client.clone(), self.spawn());
        let (server, gamertag, code) = (server.to_owned(), gamertag.trim().to_owned(), code.trim().to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(Done::SignedIn(sign_in_with(&*client, &server, &gamertag, &code)));
        });
        Ok(())
    }

    fn spawn(&mut self) -> mpsc::Sender<Done> {
        let (tx, rx) = mpsc::channel();
        self.job = Some(rx);
        tx
    }

    fn signed_in(&mut self) -> Result<LocalEntry, String> {
        self.entry()
            .cloned()
            .ok_or_else(|| "Sign in to Live first, with your gamertag and sign-in code".to_owned())
    }

    /// Uploads and waits for the answer.
    pub fn upload(&mut self, document: &str, preview: Option<&[u8]>) -> Result<Uploaded, String> {
        let entry = self.signed_in()?;
        if self.job.is_some() {
            return Err("Live is busy with the last request".into());
        }
        self.client.upload(&entry, document, preview)
    }

    /// Uploads on a thread; [`Self::poll`] finishes it.
    pub fn start_upload(&mut self, document: String, preview: Option<Vec<u8>>) -> Result<(), String> {
        let entry = self.signed_in()?;
        if self.job.is_some() {
            return Err("Live is busy with the last request".into());
        }
        let (client, tx) = (self.client.clone(), self.spawn());
        std::thread::spawn(move || {
            let _ = tx.send(Done::Uploaded(client.upload(&entry, &document, preview.as_deref())));
        });
        Ok(())
    }

    /// The signed-in account with no request in flight.
    fn free(&mut self) -> Result<LocalEntry, String> {
        let entry = self.signed_in()?;
        if self.job.is_some() {
            return Err("Live is busy with the last request".into());
        }
        Ok(entry)
    }

    /// Publishes package `id` and waits for the answer.
    pub fn publish(&mut self, id: &str, p: &Publish) -> Result<Published, String> {
        let entry = self.free()?;
        let answer = share(&*self.client, &entry, p, &AtomicUsize::new(0));
        self.published(id.to_owned(), answer.clone());
        answer
    }

    /// Publishes package `id` on a thread; [`Self::poll`] finishes it.
    pub fn start_publish(&mut self, id: &str, p: Publish) -> Result<(), String> {
        self.start_sending(id, p, share, false)
    }

    /// Sends the newer words and picture of package `id` and waits for the
    /// answer.
    pub fn reword(&mut self, id: &str, p: &Publish) -> Result<Published, String> {
        let entry = self.free()?;
        let answer = reword(&*self.client, &entry, p, &AtomicUsize::new(0));
        self.published(id.to_owned(), answer.clone());
        answer
    }

    /// Sends those on a thread; [`Self::poll`] finishes it.
    pub fn start_reword(&mut self, id: &str, p: Publish) -> Result<(), String> {
        self.start_sending(id, p, reword, true)
    }

    fn start_sending(&mut self, id: &str, p: Publish, send: SendIt, words: bool) -> Result<(), String> {
        let entry = self.free()?;
        let sent = Arc::new(AtomicUsize::new(0));
        self.sending = Some(Sending { id: id.to_owned(), files: p.files.len(), words, sent: sent.clone() });
        self.shared = None;
        let (client, tx, id) = (self.client.clone(), self.spawn(), id.to_owned());
        std::thread::spawn(move || {
            let _ = tx.send(Done::Published(id, send(&*client, &entry, &p, &sent)));
        });
        Ok(())
    }

    /// Keeps how a share went. What Live lists is read again after one.
    fn published(&mut self, id: String, answer: Result<Published, String>) {
        self.sending = None;
        if answer.is_ok() {
            self.packages = None;
        }
        self.shared = Some((id, answer));
    }

    /// Reads what Live has of packages, and of `looked` in full, waiting for
    /// the answer.
    pub fn read_packages(&mut self, looked: Option<PackageId>) -> Result<(), String> {
        let entry = self.signed_in()?;
        self.listing = None;
        match self.packages.insert(listed(&*self.client, &entry, looked)) {
            Ok(_) => Ok(()),
            Err(e) => Err(e.clone()),
        }
    }

    /// Starts that read on its own thread when a signed-in account has not
    /// had one yet, or had one that looked at another package than the one
    /// Live lists as `looked`. It is a look, not a request of the person's:
    /// it does not keep one from starting, and why it failed stays on the
    /// page.
    pub fn look_at_packages(&mut self, looked: Option<PackageId>) {
        if self.listing.is_some() {
            return;
        }
        let Some(entry) = self.entry().cloned() else { return };
        let read = match (&self.packages, &looked) {
            (None, _) => false,
            (Some(Ok(live)), Some(id)) => live.looked == looked || !live.has(id, &entry),
            (Some(_), _) => true,
        };
        if read {
            return;
        }
        let (client, (tx, rx)) = (self.client.clone(), mpsc::channel());
        self.listing = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(listed(&*client, &entry, looked));
        });
    }

    fn poll_packages(&mut self) {
        let answer = match self.listing.as_ref().map(mpsc::Receiver::try_recv) {
            None | Some(Err(mpsc::TryRecvError::Empty)) => return,
            Some(Ok(answer)) => answer,
            Some(Err(mpsc::TryRecvError::Disconnected)) => Err("Live did not answer".into()),
        };
        self.listing = None;
        self.packages = Some(answer);
    }

    /// The playlists Live serves, waiting for the answer.
    pub fn read_playlists(&mut self) -> Result<Served, String> {
        let entry = self.free()?;
        self.client.playlists(&entry)
    }

    /// Serves `next` in place of the playlists whose hash is `seen`,
    /// waiting for the answer.
    pub fn replace_playlists(&mut self, seen: &str, next: &Served) -> Result<Replaced, String> {
        let entry = self.free()?;
        self.client.replace_playlists(&entry, seen, next)
    }

    /// Finishes a request that has answered: the line to report.
    pub fn poll(&mut self) -> Option<Result<String, String>> {
        self.poll_admin();
        self.poll_packages();
        let rx = self.job.as_ref()?;
        let done = match rx.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.job = None;
                self.sending = None;
                return Some(Err("Live did not answer".into()));
            }
        };
        self.job = None;
        let line = match done {
            Done::SignedIn(Ok((entry, admin))) => {
                let who = entry.gamertag.clone();
                self.keep(entry, admin).map(|()| format!("Signed in to Live as {who}"))
            }
            Done::SignedIn(Err(e)) | Done::Uploaded(Err(e)) => Err(e),
            Done::Uploaded(Ok(u)) => Ok(if u.created {
                format!("Uploaded {} to Live", u.name)
            } else {
                format!("{} is on Live already", u.name)
            }),
            Done::Published(id, answer) => {
                self.published(id, answer.clone());
                answer.map(|p| landed(&p))
            }
        };
        self.note = Some(line.clone());
        Some(line)
    }
}

// ---------- the app ----------

/// The one-line refusals an upload gives before it asks Live.
pub fn check_picture(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() > MAX_PREVIEW {
        return Err(format!("The preview picture is over {} KB", MAX_PREVIEW / 1024));
    }
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("The preview picture is not a PNG".into());
    }
    Ok(())
}

/// What the bar's Live menu and the Forge window's **Sign in to Live** do.
#[derive(Clone, Debug, PartialEq)]
pub enum LiveAction {
    /// Sign in with a gamertag and a sign-in code.
    SignIn { gamertag: String, code: String },
    /// Forget the sign-in.
    SignOut,
    /// Open the bar's Live menu.
    Menu,
}

impl App {
    /// [`super::Action::Live`].
    pub(super) fn run_live(&mut self, action: LiveAction) {
        match action {
            LiveAction::SignIn { gamertag, code } => self.live_sign_in_start(&gamertag, &code),
            LiveAction::SignOut => self.live_sign_out(),
            LiveAction::Menu => self.live_menu_open(),
        }
    }

    /// Why the Playlists tool does not open: it is a Live admin's, and the
    /// signed-in account is not one (or none is signed in). `None` for an
    /// admin. Every outside way in asks (the Live menu shows its row to an
    /// admin alone): `Action::OpenPage("playlists")`, `shell.open`,
    /// `doc.open`, `shell.panel`, `--hopper` and `--tool playlists`; the
    /// palette and the command pane hide its rows ([`LiveAccount::is_admin`]).
    pub fn playlists_refusal(&mut self) -> Option<&'static str> {
        (!self.live_account.admin_now()).then_some(PLAYLISTS_NOT_ADMIN)
    }

    /// The signed-in gamertag, reading the Keychain the first time.
    pub fn live_gamertag(&mut self) -> Option<String> {
        self.live_account.gamertag()
    }

    /// `live.status`.
    pub fn live_status(&mut self) -> Value {
        let busy = self.live_account.busy();
        let admin = self.live_account.admin_now();
        match self.live_account.entry() {
            Some(e) => json!({
                "signed_in": true,
                "gamertag": e.gamertag,
                "xuid": e.xuid.to_string(),
                "server": e.server,
                "admin": admin,
                "busy": busy,
            }),
            None => json!({"signed_in": false, "admin": false, "busy": busy}),
        }
    }

    /// The document and picture an upload sends: the open variant in its
    /// play form (without the session's kit), checked as Live will check
    /// it, and the picture at `preview`. Each refusal is one line.
    pub fn forge_upload_inputs(
        &mut self,
        preview: Option<&str>,
    ) -> Result<(String, Option<Vec<u8>>), String> {
        if self.live_account.entry().is_none() {
            return Err("Sign in to Live first, with your gamertag and sign-in code".into());
        }
        let open = self
            .forge_variants
            .open
            .as_ref()
            .ok_or("No Forge variant is open")?;
        let doc: ForgeDoc = forge_doc::play_form(&open.doc);
        doc.check_variant().map_err(|e| format!("Not a map variant: {e}"))?;
        let text = doc.canonical_json().map_err(|e| e.to_string())?;
        if text.len() > MAX_DOCUMENT {
            return Err(format!("The variant is over {} KiB", MAX_DOCUMENT / 1024));
        }
        let picture = match preview.map(str::trim).filter(|p| !p.is_empty()) {
            Some(path) => {
                let bytes = std::fs::read(Path::new(path))
                    .map_err(|_| format!("Can't read the preview picture {path}"))?;
                check_picture(&bytes)?;
                Some(bytes)
            }
            None => None,
        };
        Ok((text, picture))
    }

    /// `forge.upload`: waits for Live's answer.
    pub fn forge_upload_now(&mut self, preview: Option<&str>) -> Result<Value, String> {
        let (text, picture) = self.forge_upload_inputs(preview)?;
        let u = self.live_account.upload(&text, picture.as_deref())?;
        Ok(json!({
            "id": u.id,
            "name": u.name,
            "created": u.created,
            "gamertag": self.live_account.gamertag(),
            "document_url": format!("/v1/map-variants/{}/document", u.id),
        }))
    }

    /// The window's **Upload to Live**: starts the request.
    pub fn forge_upload_start(&mut self, preview: Option<&str>) {
        match self
            .forge_upload_inputs(preview)
            .and_then(|(text, picture)| self.live_account.start_upload(text, picture))
        {
            Ok(()) => self.live_account.note = Some(Ok("Uploading to Live".into())),
            Err(e) => self.live_failed(e),
        }
    }

    /// The window's **Preview**: renders the view as the variant's picture.
    pub fn preview_request(&mut self) {
        match crate::api::preview_picture(self) {
            Ok(path) => {
                self.live_account.note = Some(Ok("Rendered the view as the preview picture".into()));
                self.live_account.preview = Some(path);
            }
            Err(e) => self.live_failed(e),
        }
    }

    /// The window's **Sign in**: starts the request.
    pub fn live_sign_in_start(&mut self, gamertag: &str, code: &str) {
        match self.live_account.start_sign_in(gamertag, code, live_proto::DEFAULT_SERVER) {
            Ok(()) => self.live_account.note = Some(Ok("Signing in to Live".into())),
            Err(e) => self.live_failed(e),
        }
    }

    /// The window's **Sign out**.
    pub fn live_sign_out(&mut self) {
        match self.live_account.sign_out() {
            Ok(()) => {
                self.live_account.note = None;
                self.info("Signed out of Live");
            }
            Err(e) => self.live_failed(e),
        }
    }

    fn live_failed(&mut self, line: String) {
        self.live_account.note = Some(Err(line.clone()));
        self.error(line);
    }

    /// Opens the bar's Live menu from elsewhere.
    pub fn live_menu_open(&mut self) {
        self.live_account.open_menu = true;
    }

    /// The signed-in gamertag as last read, for a window that cannot read
    /// the Keychain itself ([`Self::poll_live`] reads it when one shows).
    pub fn shown_gamertag(&self) -> Option<&str> {
        self.live_account.entry_ref().map(|e| e.gamertag.as_str())
    }

    /// Finishes a request that has answered, once a frame. The Keychain is
    /// read the first frame the Forge variant document is in front.
    pub fn poll_live(&mut self) {
        self.live_account.entry();
        match self.live_account.poll() {
            Some(Ok(line)) => self.info(line),
            Some(Err(line)) => self.error(line),
            None => {}
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
