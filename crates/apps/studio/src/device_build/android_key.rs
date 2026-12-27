//! The Android debug key that signs Quest APKs: `~/.android/debug.keystore`,
//! the file `ship/platform/quest/build.sh` signs with. A headset keeps an
//! app's saves only for updates signed with the key that installed it, so a
//! second Mac needs the first Mac's key before it updates the app. The
//! Devices page's **Export key** and **Import key** copy the file
//! ([`export`], [`import`]); the agent API reports the key and never moves it.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use device_play::quest;
use device_play::tools::{Fail, Real, Stop, Tools};

use super::signing::{TIMEOUT, output};

/// The store and key password of an Android debug keystore, as the recipes
/// pass it to `apksigner`. Public knowledge: the file is the secret.
const PASSWORD: &str = "android";
const OPENSSL: &str = "/usr/bin/openssl";
/// One key and its certificate: larger is not a debug keystore.
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Key {
    /// Where the recipes sign from.
    pub path: PathBuf,
    pub state: State,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Missing,
    Present(Certificate),
    /// The file is there but does not open as a debug key, in words.
    Unusable(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Certificate {
    /// SHA-256 of the signing certificate, lowercase hex without colons:
    /// the digest `apksigner verify --print-certs` prints for an APK.
    pub fingerprint: String,
    /// The first and the last day it is valid, `YYYY-MM-DD`.
    pub from: String,
    pub until: String,
}

impl Certificate {
    /// The start of the fingerprint as the page shows it: uppercase, four
    /// hexadecimal digits at a time.
    pub fn groups(&self) -> String {
        self.fingerprint[..16]
            .as_bytes()
            .chunks(4)
            .map(|group| String::from_utf8_lossy(group).to_ascii_uppercase())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Why a key could not be read, exported or imported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No regular file is at the path.
    Missing,
    /// The path is a link to the file, not the file.
    Link,
    /// Not a PKCS12 keystore, another password, or no key the debug
    /// password unlocks.
    NotADebugKey,
    /// The destination is inside a Git checkout.
    InCheckout,
    /// The destination is the key's own file or folder.
    BesideKey,
    /// The destination is not an absolute path.
    Relative,
    /// Reading or writing a file: the system's words, without the path.
    Io(String),
    /// Neither openssl nor the JDK's keytool is there, or it did not answer.
    Tool,
}

impl Refusal {
    pub fn words(&self) -> String {
        match self {
            Self::Missing => "There is no file to read.".into(),
            Self::Link => "Choose the key file itself, not a link to it.".into(),
            Self::NotADebugKey => {
                "That file is not an Android debug keystore: a PKCS12 file that opens with \
                 the debug password."
                    .into()
            }
            Self::InCheckout => {
                "Keep the key outside Git. Choose a folder that is not a checkout.".into()
            }
            Self::BesideKey => "The key is already where the recipes sign from.".into(),
            Self::Relative => "Choose where to save the key.".into(),
            Self::Io(why) => why.clone(),
            Self::Tool => {
                "The key could not be read. Set up the Quest's tools on the Devices page, then try again.".into()
            }
        }
    }
}

/// What an export wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    pub certificate: Certificate,
    pub path: PathBuf,
}

/// What an import did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Imported {
    pub certificate: Certificate,
    /// The key that was there, when another one replaced it.
    pub replaced: Option<State>,
    /// Where that key was kept, beside the new one.
    pub backup: Option<PathBuf>,
}

/// The two ways a key moves between Macs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyOp {
    /// Copy this Mac's key to a file.
    Export,
    /// Make a keystore file this Mac's key.
    Import,
}

impl KeyOp {
    pub fn name(self) -> &'static str {
        match self {
            Self::Export => "export",
            Self::Import => "import",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "export" => Some(Self::Export),
            "import" => Some(Self::Import),
            _ => None,
        }
    }

    /// What the Review panel calls an export or an import of the key.
    pub fn title(self) -> &'static str {
        match self {
            Self::Export => "Export Android debug key",
            Self::Import => "Import Android debug key",
        }
    }
}

/// What an export or an import comes to once its file is checked: what
/// the owner's Accept would do, and the certificate the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    Export(Certificate),
    Import(Certificate),
    /// The keystore is this Mac's key already: nothing to ask.
    AlreadyThere(Certificate),
}

#[cfg(test)]
thread_local! {
    /// Where [`path`] answers in a test: that thread's own key, so no
    /// test reads or replaces the user's.
    static TEST_KEY: std::cell::RefCell<Option<PathBuf>> =
        const { std::cell::RefCell::new(None) };
}

/// Where the recipes on this Mac sign from.
pub fn path() -> PathBuf {
    #[cfg(test)]
    {
        let set = TEST_KEY.with(|slot| slot.borrow().clone());
        if set.is_some() {
            return set.unwrap_or_default();
        }
    }
    std::env::home_dir().unwrap_or_default().join(".android").join("debug.keystore")
}

/// Makes [`path`] answer `key` until the returned guard is dropped. Tests
/// only: the recipes read `~/.android/debug.keystore` whatever this says.
#[cfg(test)]
pub(crate) fn use_key_for_test(key: PathBuf) -> impl Drop {
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            TEST_KEY.with(|slot| *slot.borrow_mut() = None);
        }
    }
    TEST_KEY.with(|slot| *slot.borrow_mut() = Some(key));
    Reset
}

/// The debug key on this Mac.
pub fn key() -> Key {
    at(&path())
}

/// Check an export or an import without doing it, for the owner's verdict.
pub fn ask(op: KeyOp, path: &Path) -> Result<Ask, Refusal> {
    match op {
        KeyOp::Export => check_export(&self::path(), path).map(Ask::Export),
        KeyOp::Import => {
            let certificate = read(path)?;
            Ok(match at(&self::path()).state {
                State::Present(here) if here == certificate => Ask::AlreadyThere(certificate),
                _ => Ask::Import(certificate),
            })
        }
    }
}

/// The key at `path`: what is there, or what is wrong with it.
pub fn at(path: &Path) -> Key {
    let state = match read(path) {
        Ok(certificate) => State::Present(certificate),
        Err(Refusal::Missing) => State::Missing,
        Err(why) => State::Unusable(why.words()),
    };
    Key {
        path: path.to_owned(),
        state,
    }
}

/// Read a keystore as a debug key: the debug password opens its store and
/// unlocks its key, and it holds a certificate.
pub fn read(path: &Path) -> Result<Certificate, Refusal> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Refusal::Missing),
        Err(e) => return Err(io(e)),
    };
    if meta.file_type().is_symlink() {
        return Err(Refusal::Link);
    }
    if !meta.is_file() {
        return Err(Refusal::Missing);
    }
    if !(16..=MAX_BYTES).contains(&meta.len()) {
        return Err(Refusal::NotADebugKey);
    }
    let file = path
        .to_str()
        .ok_or_else(|| Refusal::Io("The path is not text.".into()))?;
    if !Path::new(OPENSSL).is_file() {
        return by_keytool(file);
    }
    let until = Instant::now() + Duration::from_secs(5);
    let password = format!("pass:{PASSWORD}");
    // The key's text reaches this process's pipe and no further: the
    // call only says whether the debug password unlocks it.
    openssl(
        &[
            "pkcs12",
            "-in",
            file,
            "-passin",
            &password,
            "-nocerts",
            "-nodes",
            "-passout",
            "pass:none",
        ],
        None,
        until,
    )?;
    let pem = openssl(
        &[
            "pkcs12",
            "-in",
            file,
            "-passin",
            &password,
            "-nokeys",
            "-clcerts",
            "-passout",
            "pass:none",
        ],
        None,
        until,
    )?;
    let info = openssl(
        &[
            "x509",
            "-noout",
            "-fingerprint",
            "-sha256",
            "-startdate",
            "-enddate",
        ],
        Some(&pem),
        until,
    )?;
    certificate(&info).ok_or(Refusal::NotADebugKey)
}

/// [`read`] where there is no openssl, as on Windows: by the JDK's own tool,
/// which Android's signer comes with. It says what the certificate is and
/// that a key is with it, and never the key.
fn by_keytool(file: &str) -> Result<Certificate, Refusal> {
    let call = quest::keytool(&Real::default())
        .args(["-J-Duser.language=en", "-J-Duser.country=US", "-J-Duser.timezone=UTC"])
        .args(["-list", "-v", "-keystore", file, "-storepass", PASSWORD]);
    match Real::default().run(&call, &Stop::default(), &mut |_| {}) {
        Ok(said) => keytool_certificate(&String::from_utf8_lossy(&said)).ok_or(Refusal::NotADebugKey),
        Err(Fail::Said(_)) => Err(Refusal::NotADebugKey),
        Err(Fail::Missing(_) | Fail::Stopped) => Err(Refusal::Tool),
    }
}

/// The first key's certificate of `keytool -list -v`:
///
/// ```text
/// Entry type: PrivateKeyEntry
/// Valid from: Wed Dec 02 03:40:51 UTC 2026 until: Fri Nov 24 03:40:51 UTC 2056
///          SHA256: AB:CD:...
/// ```
fn keytool_certificate(said: &str) -> Option<Certificate> {
    let (_, entry) = said.split_once("PrivateKeyEntry")?;
    let after = |start: &str| entry.lines().find_map(|l| l.trim().strip_prefix(start)).map(str::trim);
    let (from, until) = after("Valid from:")?.split_once("until:")?;
    // The day of the week goes, and the zone, which is asked to be UTC.
    let as_openssl = |date: &str| {
        let [_, month, day, time, zone, year] = date.split_whitespace().collect::<Vec<_>>()[..] else { return None };
        Some(format!("{month} {day} {time} {year} {zone}"))
    };
    certificate(&format!(
        "Fingerprint={}\nnotBefore={}\nnotAfter={}",
        after("SHA256:")?,
        as_openssl(from)?,
        as_openssl(until)?
    ))
}

/// openssl's answer. A tool that ran and refused says the file is no debug
/// key; one that is not there or did not answer in time is the tool's fault.
fn openssl(args: &[&str], input: Option<&str>, until: Instant) -> Result<String, Refusal> {
    if !Path::new(OPENSSL).is_file() {
        return Err(Refusal::Tool);
    }
    output(OPENSSL, args, input, until).map_err(|why| {
        if why == TIMEOUT {
            Refusal::Tool
        } else {
            Refusal::NotADebugKey
        }
    })
}

/// `openssl x509`'s fingerprint and its two days. The fingerprint's label
/// is whatever the OpenSSL wrote: `SHA256 Fingerprint` for a certificate
/// on its standard input, `sha256` for one in a file, `SHA2-256` on OpenSSL 3.
fn certificate(info: &str) -> Option<Certificate> {
    let line = |start: &str| {
        info.lines()
            .find_map(|l| l.trim().strip_prefix(start))
            .map(str::trim)
    };
    let fingerprint = info
        .lines()
        .find_map(|l| l.trim().split_once("Fingerprint="))?
        .1
        .trim()
        .to_ascii_lowercase()
        .replace(':', "");
    if fingerprint.len() != 64 || !fingerprint.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some(Certificate {
        fingerprint,
        from: day(line("notBefore=")?)?,
        until: day(line("notAfter=")?)?,
    })
}

/// A day as `openssl x509` prints it: `Dec  2 03:40:51 2026 GMT`, or from
/// 2050 on `20561124034051Z`, as `YYYY-MM-DD`.
fn day(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<_> = text.split_whitespace().collect();
    let (year, month, day) = match parts.as_slice() {
        [month, day, _, year, _] => (
            year.parse::<u16>().ok()?,
            MONTHS.iter().position(|m| m == month)? as u8 + 1,
            day.parse::<u8>().ok()?,
        ),
        [text]
            if text.len() == 15
                && text.ends_with('Z')
                && text[..14].bytes().all(|b| b.is_ascii_digit()) =>
        {
            (
                text[..4].parse().ok()?,
                text[4..6].parse().ok()?,
                text[6..8].parse().ok()?,
            )
        }
        _ => return None,
    };
    if !(1900..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// Check a destination for the key at `key`: the key is a debug key, and
/// `to` is a file path outside Git and away from the key's own folder.
pub fn check_export(key: &Path, to: &Path) -> Result<Certificate, Refusal> {
    let certificate = read(key)?;
    if !to.is_absolute() {
        return Err(Refusal::Relative);
    }
    if to == key || to.parent() == key.parent() {
        return Err(Refusal::BesideKey);
    }
    if in_checkout(to) {
        return Err(Refusal::InCheckout);
    }
    let parent = to.parent().unwrap_or(Path::new(""));
    if !parent.is_dir() {
        return Err(Refusal::Io(format!(
            "{} is not a folder.",
            parent.display()
        )));
    }
    Ok(certificate)
}

/// Copy the debug key at `key` to `to`, for this user alone to read. The
/// destination stays out of Git and away from the key's own folder
/// ([`check_export`]).
pub fn export(key: &Path, to: &Path) -> Result<Exported, Refusal> {
    let certificate = check_export(key, to)?;
    write_private(to, &std::fs::read(key).map_err(io)?)?;
    Ok(Exported {
        certificate,
        path: to.to_owned(),
    })
}

/// Make the debug keystore at `from` the key at `key`: the same check the
/// export passed, a copy of the key that was there kept beside it, then the
/// new key in its place. The key that is already there is left alone.
pub fn import(from: &Path, key: &Path) -> Result<Imported, Refusal> {
    let certificate = read(from)?;
    let new = std::fs::read(from).map_err(io)?;
    let old = std::fs::read(key).ok();
    if old.as_ref() == Some(&new) {
        return Ok(Imported {
            certificate,
            replaced: None,
            backup: None,
        });
    }
    let replaced = old.as_ref().map(|_| at(key).state);
    let mut backup = None;
    if let Some(old) = &old {
        let free = free_backup(key);
        write_private(&free, old)?;
        backup = Some(free);
    }
    if let Some(dir) = key.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    write_private(key, &new)?;
    Ok(Imported {
        certificate,
        replaced,
        backup,
    })
}

/// Whether `path` is inside a Git checkout (a `.git` folder or file above it).
fn in_checkout(path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .any(|dir| dir.join(".git").exists())
}

/// The first `debug.keystore.backup`, `debug.keystore.backup-1`, ... that
/// is free beside `key`, so each replaced key keeps its own copy.
fn free_backup(key: &Path) -> PathBuf {
    let beside = |n: u32| {
        key.with_file_name(if n == 0 {
            "debug.keystore.backup".to_owned()
        } else {
            format!("debug.keystore.backup-{n}")
        })
    };
    (0..)
        .map(beside)
        .find(|p| !p.exists())
        .unwrap_or_else(|| beside(0))
}

/// Write `bytes` to `path` through a new file in its folder, readable by
/// this user alone, so a reader never sees half a key.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), Refusal> {
    let dir = path.parent().unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .map_or_else(|| "key".into(), |n| n.to_string_lossy().into_owned());
    let tmp = dir.join(format!(".{name}.incoming"));
    let _ = std::fs::remove_file(&tmp);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp).map_err(io)?;
    let written = file.write_all(bytes).map_err(io);
    drop(file);
    let done = written.and_then(|()| std::fs::rename(&tmp, path).map_err(io));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

fn io(error: std::io::Error) -> Refusal {
    Refusal::Io(error.to_string())
}

/// A debug keystore made the way Android's tools make one: PKCS12, the
/// debug password, a key and its certificate. For the tests, here and in
/// the API's.
#[cfg(all(test, target_os = "macos"))]
pub(crate) fn test_keystore(dir: &Path, name: &str, password: &str) -> PathBuf {
    fn text(path: &Path) -> &str {
        path.to_str().unwrap()
    }
    let run = |args: &[&str]| {
        let out = std::process::Command::new(OPENSSL)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    let (key, cert, file) = (
        dir.join(format!("{name}.key")),
        dir.join(format!("{name}.crt")),
        dir.join(format!("{name}.p12")),
    );
    let pass = format!("pass:{password}");
    run(&[
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-keyout",
        text(&key),
        "-out",
        text(&cert),
        "-days",
        "2",
        "-subj",
        "/CN=Android Debug/O=Android/C=US",
    ]);
    run(&[
        "pkcs12",
        "-export",
        "-inkey",
        text(&key),
        "-in",
        text(&cert),
        "-out",
        text(&file),
        "-passout",
        &pass,
        "-name",
        "androiddebugkey",
    ]);
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openssl_output_becomes_a_certificate() {
        let info = "SHA256 Fingerprint=A9:9B:DD:19:F8:9D:FE:21:09:5A:A4:08:E8:1B:F5:CB:27:0B:71:B5:DB:5F:AF:96:7E:C5:40:48:9D:04:E3:FD\nnotBefore=Dec  2 03:40:51 2026 GMT\nnotAfter=Nov 24 03:40:51 2056 GMT\n";
        let cert = certificate(info).unwrap();
        assert_eq!(
            cert.fingerprint,
            "a99bdd19f89dfe21095aa408e81bf5cb270b71b5db5faf967ec540489d04e3fd"
        );
        assert_eq!(
            (cert.from.as_str(), cert.until.as_str()),
            ("2026-12-02", "2056-11-24")
        );
        assert_eq!(cert.groups(), "A99B DD19 F89D FE21");
        // The label depends on where the certificate came from and on the OpenSSL.
        for label in ["sha256 Fingerprint=", "SHA2-256 Fingerprint="] {
            let other = info.replace("SHA256 Fingerprint=", label);
            assert_eq!(certificate(&other), Some(cert.clone()));
        }
        for bad in [
            info.replace("Fingerprint=A9", "Fingerprint="),
            info.replace("Dec  2", "Foo  2"),
            info.replace("2026 GMT", "26 GMT"),
            info.replace("notAfter=", "until="),
        ] {
            assert!(certificate(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn keytool_output_becomes_the_same_certificate() {
        let hex = vec!["AB"; 32].join(":");
        let said = format!(
            "Keystore type: PKCS12\n\nAlias name: androiddebugkey\nEntry type: PrivateKeyEntry\n\
             Certificate chain length: 1\nOwner: C=US, O=Android, CN=Android Debug\n\
             Valid from: Wed Dec 02 03:40:51 UTC 2026 until: Fri Nov 24 03:40:51 UTC 2056\n\
             Certificate fingerprints:\n\t SHA1: 01:02\n\t SHA256: {hex}\n"
        );
        let made = keytool_certificate(&said).unwrap();
        assert_eq!((made.from.as_str(), made.until.as_str()), ("2026-12-02", "2056-11-24"));
        assert_eq!(made.fingerprint, "ab".repeat(32));
        // A certificate alone signs nothing.
        assert_eq!(keytool_certificate(&said.replace("PrivateKeyEntry", "trustedCertEntry")), None);
        assert_eq!(keytool_certificate(""), None);
    }

    #[test]
    fn days_take_the_forms_openssl_prints_them_in() {
        assert_eq!(
            day("Dec  2 03:40:51 2026 GMT").as_deref(),
            Some("2026-12-02")
        );
        assert_eq!(
            day("Jan 31 23:59:59 1999 GMT").as_deref(),
            Some("1999-01-31")
        );
        assert_eq!(day("20561124034051Z").as_deref(), Some("2056-11-24"));
        for bad in [
            "",
            "Dec 32 03:40:51 2026 GMT",
            "Nop 2 03:40:51 2026 GMT",
            "20561324034051Z",
            "2056112403405Z",
            "Dec 2 03:40:51 26 GMT",
        ] {
            assert!(day(bad).is_none(), "{bad}");
        }
    }

    /// What `apksigner verify --print-certs` reports for a certificate.
    #[cfg(target_os = "macos")]
    fn fingerprint(cert: &Path) -> String {
        let out = std::process::Command::new(OPENSSL)
            .args([
                "x509",
                "-in",
                cert.to_str().unwrap(),
                "-noout",
                "-fingerprint",
                "-sha256",
            ])
            .env("OPENSSL_CONF", "/dev/null")
            .output()
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout)
            .unwrap()
            .split_once('=')
            .unwrap()
            .1
            .trim()
            .to_ascii_lowercase()
            .replace(':', "")
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_debug_keystore_reads_with_its_certificate_and_days() {
        let t = tempfile::tempdir().unwrap();
        let file = test_keystore(t.path(), "one", PASSWORD);
        let cert = read(&file).unwrap();
        assert_eq!(cert.fingerprint, fingerprint(&t.path().join("one.crt")));
        assert_eq!(cert.fingerprint.len(), 64);
        assert!(
            cert.fingerprint
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        );
        let grouped = cert.fingerprint[..16]
            .to_ascii_uppercase()
            .as_bytes()
            .chunks(4)
            .map(|g| std::str::from_utf8(g).unwrap())
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(cert.groups(), grouped);
        assert_eq!((cert.from.len(), cert.until.len()), (10, 10));
        // Two days of validity: never the same day.
        assert_ne!(cert.from, cert.until);
        assert_eq!(
            at(&file),
            Key {
                path: file,
                state: State::Present(cert)
            }
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn another_password_or_another_file_is_not_a_debug_key() {
        let t = tempfile::tempdir().unwrap();
        let locked = test_keystore(t.path(), "locked", "secret");
        assert_eq!(read(&locked), Err(Refusal::NotADebugKey));
        assert!(matches!(at(&locked).state, State::Unusable(_)));
        let text = b"not a keystore at all, but long enough to be checked";
        let notes = t.path().join("notes.txt");
        std::fs::write(&notes, text).unwrap();
        assert_eq!(read(&notes), Err(Refusal::NotADebugKey));
        std::fs::write(t.path().join("tiny"), b"x").unwrap();
        assert_eq!(read(&t.path().join("tiny")), Err(Refusal::NotADebugKey));
        let missing = t.path().join("missing");
        assert_eq!(read(&missing), Err(Refusal::Missing));
        assert_eq!(read(t.path()), Err(Refusal::Missing));
        assert_eq!(at(&missing).state, State::Missing);
        std::os::unix::fs::symlink(&locked, t.path().join("link")).unwrap();
        assert_eq!(read(&t.path().join("link")), Err(Refusal::Link));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn export_copies_the_key_outside_git_for_this_user_alone() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let key = test_keystore(t.path(), "key", PASSWORD);
        let out = t.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let to = out.join("quest-debug.keystore");
        let exported = export(&key, &to).unwrap();
        assert_eq!(
            exported,
            Exported {
                certificate: read(&key).unwrap(),
                path: to.clone()
            }
        );
        assert_eq!(std::fs::read(&to).unwrap(), std::fs::read(&key).unwrap());
        assert_eq!(
            std::fs::metadata(&to).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // Exporting again replaces the copy, leaving no half-written file.
        export(&key, &to).unwrap();
        assert!(!out.join(".quest-debug.keystore.incoming").exists());
        // The key's own folder, a checkout and a relative path are refused.
        assert_eq!(export(&key, &key), Err(Refusal::BesideKey));
        assert_eq!(
            export(&key, &t.path().join("copy.keystore")),
            Err(Refusal::BesideKey)
        );
        let repo = t.path().join("repo");
        std::fs::create_dir_all(repo.join("deep/.git")).unwrap();
        assert_eq!(
            export(&key, &repo.join("deep/quest.keystore")),
            Err(Refusal::InCheckout)
        );
        assert_eq!(
            export(&key, Path::new("quest-debug.keystore")),
            Err(Refusal::Relative)
        );
        assert!(matches!(
            export(&key, &t.path().join("nowhere/quest.keystore")),
            Err(Refusal::Io(why)) if why.ends_with("is not a folder.")
        ));
        assert_eq!(
            export(&t.path().join("missing"), &to),
            Err(Refusal::Missing)
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn import_puts_the_new_key_in_place_and_keeps_each_old_one_beside_it() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let key = t.path().join("home/.android/debug.keystore");
        let backup = key.with_file_name("debug.keystore.backup");
        let (a, b, c) = (
            test_keystore(t.path(), "a", PASSWORD),
            test_keystore(t.path(), "b", PASSWORD),
            test_keystore(t.path(), "c", PASSWORD),
        );
        // No key yet: the first one needs no backup.
        let imported = import(&a, &key).unwrap();
        assert_eq!((imported.replaced, imported.backup), (None, None));
        assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&a).unwrap());
        assert_eq!(
            std::fs::metadata(&key).unwrap().permissions().mode() & 0o777,
            0o600
        );
        // The key that is already there is left alone.
        let again = import(&a, &key).unwrap();
        assert_eq!((again.replaced, again.backup), (None, None));
        assert!(!backup.exists());
        // Another key: the old one is kept, each under its own name.
        let imported = import(&b, &key).unwrap();
        assert_eq!(imported.replaced, Some(State::Present(read(&a).unwrap())));
        assert_eq!(imported.backup, Some(backup.clone()));
        assert_eq!(std::fs::read(&backup).unwrap(), std::fs::read(&a).unwrap());
        assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&b).unwrap());
        let imported = import(&c, &key).unwrap();
        assert_eq!(imported.replaced, Some(State::Present(read(&b).unwrap())));
        assert_eq!(
            imported.backup,
            Some(key.with_file_name("debug.keystore.backup-1"))
        );
        assert_eq!(
            std::fs::read(key.with_file_name("debug.keystore.backup-1")).unwrap(),
            std::fs::read(&b).unwrap()
        );
        assert_eq!(std::fs::read(&backup).unwrap(), std::fs::read(&a).unwrap());
        // A file that is not a key changes nothing.
        let junk = t.path().join("junk");
        std::fs::write(
            &junk,
            b"not a keystore at all, but long enough to be checked",
        )
        .unwrap();
        assert_eq!(import(&junk, &key), Err(Refusal::NotADebugKey));
        assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&c).unwrap());
        assert!(!key.with_file_name(".debug.keystore.incoming").exists());
    }

    /// What an export or an import comes to before anything moves: the
    /// question for the owner, or none when the key is already here.
    #[cfg(target_os = "macos")]
    #[test]
    fn an_ask_checks_the_file_and_moves_nothing() {
        let t = tempfile::tempdir().unwrap();
        let key = t.path().join("home/.android/debug.keystore");
        let _own = use_key_for_test(key.clone());
        assert_eq!(path(), key);
        let (a, b) = (
            test_keystore(t.path(), "a", PASSWORD),
            test_keystore(t.path(), "b", PASSWORD),
        );
        let out = t.path().join("out");
        std::fs::create_dir(&out).unwrap();
        let to = out.join("quest-debug.keystore");
        // No key here yet: there is nothing to export.
        assert!(matches!(ask(KeyOp::Export, &to), Err(Refusal::Missing)));
        assert_eq!(
            ask(KeyOp::Import, &a).unwrap(),
            Ask::Import(read(&a).unwrap())
        );
        assert!(!key.exists());
        assert!(!to.exists());
        // With a key here, the same file again is no question.
        import(&a, &key).unwrap();
        let here = read(&a).unwrap();
        assert_eq!(
            ask(KeyOp::Import, &a).unwrap(),
            Ask::AlreadyThere(here.clone())
        );
        assert_eq!(
            ask(KeyOp::Import, &b).unwrap(),
            Ask::Import(read(&b).unwrap())
        );
        assert_eq!(ask(KeyOp::Export, &to).unwrap(), Ask::Export(here));
        assert_eq!(
            ask(KeyOp::Export, Path::new("quest.keystore")),
            Err(Refusal::Relative)
        );
        assert!(!to.exists());
        assert_eq!(std::fs::read(&key).unwrap(), std::fs::read(&a).unwrap());
    }
}
