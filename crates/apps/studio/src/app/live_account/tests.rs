//! The Live account over a fake Live and a vault in memory: the sign-in is
//! kept as the Keychain keeps it, read back, and forgotten on sign out; a
//! request on its thread finishes at the next poll.

use std::sync::{Arc, Mutex};

use live_proto::sign::KeyPair;

use super::*;

pub(crate) fn entry(gamertag: &str) -> LocalEntry {
    LocalEntry {
        xuid: live_proto::Xuid(0x9000_0000_0000_0001),
        gamertag: gamertag.into(),
        id: "acct:9000000000000001@live.test".into(),
        server: "https://live.test".into(),
        server_id: "live.test".into(),
        key: Arc::new(KeyPair::generate()),
    }
}

/// A Live that knows one gamertag and its code, and keeps what is sent.
/// `admin` is whether it counts that account one of its admins.
#[derive(Default)]
pub(crate) struct Fake {
    pub sent: Mutex<Vec<(String, Option<usize>)>>,
    pub refuse_with: Mutex<Option<String>>,
    pub admin: Mutex<bool>,
    /// The packages it lists.
    pub packages: Mutex<Vec<PackageSummary>>,
    /// Those in full.
    pub documents: Mutex<Vec<PackageAnswer>>,
    /// How often a package was sent to it.
    pub published: AtomicUsize,
    /// How often new words were, and whether a picture came with them.
    pub reworded: Mutex<Vec<bool>>,
    /// The playlists it serves.
    pub playlists: Mutex<Served>,
}

/// What the fake store has while one package is checked: its own files.
struct Arrived<'a>(&'a Publish);

impl live_proto::packages::Holdings for Arrived<'_> {
    fn is_retail(&self, _: &content_hash::Sha256) -> bool {
        false
    }
    fn file(&self, h: &content_hash::Sha256) -> live_proto::packages::FileState {
        if self.0.files.iter().any(|(_, bytes)| content_hash::Sha256::of(bytes) == *h) {
            live_proto::packages::FileState::Stored
        } else {
            live_proto::packages::FileState::Missing
        }
    }
    fn model_uploads(&self, _: live_proto::Xuid) -> bool {
        false
    }
}

impl LiveClient for Fake {
    fn sign_in(&self, _: &str, gamertag: &str, code: &str) -> Result<LocalEntry, String> {
        if gamertag == "Maker" && code.replace('-', "") == "123456" {
            Ok(entry("Maker"))
        } else {
            Err("Wrong code. Wait for the next one and try again.".into())
        }
    }

    fn is_admin(&self, _: &LocalEntry) -> Result<bool, String> {
        Ok(*self.admin.lock().unwrap())
    }

    fn upload(&self, _: &LocalEntry, document: &str, preview: Option<&[u8]>) -> Result<Uploaded, String> {
        if let Some(why) = self.refuse_with.lock().unwrap().clone() {
            return Err(why);
        }
        self.sent.lock().unwrap().push((document.to_owned(), preview.map(<[u8]>::len)));
        Ok(Uploaded { id: "ab".repeat(32), name: "Castle".into(), created: true })
    }

    fn publish(&self, entry: &LocalEntry, p: &Publish, sent: &AtomicUsize) -> Result<Published, String> {
        use live_proto::packages;
        if let Some(why) = self.refuse_with.lock().unwrap().clone() {
            return Err(why);
        }
        let stream = packages::stream(&p.document.id().map_err(|e| e.to_string())?);
        let id = packages::check(&p.document, &stream, entry.xuid, &Arrived(p)).map_err(|e| format!("Live refused: {e}"))?;
        sent.store(p.files.len(), Ordering::Relaxed);
        self.published.fetch_add(1, Ordering::Relaxed);
        let manifest = &p.document.manifest;
        let mut list = self.packages.lock().unwrap();
        let created = list.iter().all(|l| l.id != id);
        if created {
            let position = list.len() as u64 + 1;
            list.push(PackageSummary {
                id,
                slug: manifest.package.id.clone(),
                name: manifest.package.name.clone(),
                description: manifest.package.description.clone(),
                publisher: live_proto::maps::Who { xuid: entry.xuid, gamertag: entry.gamertag.clone() },
                credit: p.document.credit(),
                kinds: Vec::new(),
                items: manifest.items.len(),
                sim: manifest.has_sim_item(),
                requires: manifest.package.requires.clone(),
                features: manifest.package.features.clone(),
                size: p.files.iter().map(|(_, b)| b.len() as u64).sum(),
                published_at: format!("2027-01-{position:02}T00:00:00Z"),
                words_at: None,
                position,
            });
            self.documents.lock().unwrap().push(PackageAnswer {
                package: list.last().unwrap().clone(),
                manifest: manifest.clone(),
                lock: p.document.lock.clone(),
                jws: String::new(),
                words_jws: None,
                author: entry.id.clone(),
                position,
            });
        }
        Ok(Published { package_id: id.to_string(), name: manifest.package.name.clone(), created, words: Vec::new() })
    }

    fn reword(
        &self,
        entry: &LocalEntry,
        id: &PackageId,
        words: &Words,
        picture: Option<&[u8]>,
        sent: &AtomicUsize,
    ) -> Result<(), String> {
        use live_proto::packages;
        if let Some(why) = self.refuse_with.lock().unwrap().clone() {
            return Err(why);
        }
        let mut documents = self.documents.lock().unwrap();
        let had = documents.iter_mut().find(|a| a.package.id == *id).ok_or("Live refused: no such package")?;
        if had.package.publisher.xuid != entry.xuid {
            return Err("Live refused: only its publisher changes a package's words".into());
        }
        let was = packages::PackageDocument { manifest: had.manifest.clone(), lock: had.lock.clone(), credit: None };
        let doc = was.with_words(words).map_err(|e| format!("Live refused: {e}"))?;
        // Everything it had, and the picture if one came.
        let mut files: Vec<_> = was.lock.files.values().copied().collect();
        files.extend(picture.map(content_hash::Sha256::of));
        if doc.lock.files.values().any(|h| !files.contains(h)) {
            return Err("Live refused: upload these files first".into());
        }
        sent.store(usize::from(picture.is_some()), Ordering::Relaxed);
        self.reworded.lock().unwrap().push(picture.is_some());
        (had.manifest, had.lock) = (doc.manifest, doc.lock);
        had.package.name = words.name.clone();
        had.package.description = words.description.clone();
        had.package.words_at = Some("2027-02-01T00:00:00Z".into());
        if let Some(row) = self.packages.lock().unwrap().iter_mut().find(|p| p.id == *id) {
            *row = had.package.clone();
        }
        Ok(())
    }

    fn packages(&self, _: &LocalEntry) -> Result<Vec<PackageSummary>, String> {
        Ok(self.packages.lock().unwrap().clone())
    }

    fn package(&self, _: &LocalEntry, id: &PackageId) -> Result<Option<PackageAnswer>, String> {
        Ok(self.documents.lock().unwrap().iter().find(|a| a.package.id == *id).cloned())
    }

    fn playlists(&self, _: &LocalEntry) -> Result<Served, String> {
        Ok(self.playlists.lock().unwrap().clone())
    }

    fn replace_playlists(&self, _: &LocalEntry, seen: &str, next: &Served) -> Result<Replaced, String> {
        if let Some(why) = self.refuse_with.lock().unwrap().clone() {
            return Err(why);
        }
        let mut now = self.playlists.lock().unwrap();
        if now.hash() != seen {
            return Err(PLAYLISTS_MOVED.to_owned());
        }
        let before = std::mem::replace(&mut *now, next.clone());
        Ok(Replaced { before, variants: Ok(()) })
    }
}

pub(crate) fn account() -> (LiveAccount, Arc<MemoryVault>, Arc<Fake>) {
    let (vault, fake) = (Arc::new(MemoryVault::default()), Arc::new(Fake::default()));
    (LiveAccount::with(vault.clone(), fake.clone()), vault, fake)
}

/// An account signed in to a fake Live as one of its admins: what an
/// app needs to call `playlist.*` or see the Live menu's Playlists row.
pub(crate) fn admin() -> LiveAccount {
    let (mut live, _, fake) = account();
    *fake.admin.lock().unwrap() = true;
    live.sign_in("Maker", "123456", "https://live.test").unwrap();
    live
}

/// [`admin`], and the Live it is on serving the built-in playlists.
pub(crate) fn serving() -> (LiveAccount, Arc<Fake>) {
    let (mut live, _, fake) = account();
    *fake.admin.lock().unwrap() = true;
    let mut lineup = hopper_edit::HopperSession::new();
    lineup.new_default_set();
    let (bytes, table) = lineup.to_serve().unwrap();
    *fake.playlists.lock().unwrap() = Served { bytes, table };
    live.sign_in("Maker", "123456", "https://live.test").unwrap();
    (live, fake)
}

#[test]
fn an_admin_sign_in_reports_admin_and_sign_out_clears_it() {
    let (mut live, vault, fake) = account();
    assert!(!live.is_admin(), "signed out is no admin");
    live.sign_in("Maker", "123456", "https://live.test").unwrap();
    assert!(!live.is_admin(), "Live does not count Maker an admin");
    live.sign_out().unwrap();

    *fake.admin.lock().unwrap() = true;
    live.sign_in("Maker", "123456", "https://live.test").unwrap();
    assert!(live.is_admin());
    // A sign-in kept from an earlier run asks Live again.
    let mut next = LiveAccount::with(vault.clone(), fake.clone());
    assert!(!next.is_admin(), "not known before the vault is read");
    assert!(next.admin_now());
    live.sign_out().unwrap();
    assert!(!live.is_admin(), "sign out clears it");

    // On its thread the answer comes with the sign-in.
    live.start_sign_in("Maker", "123456", "https://live.test").unwrap();
    assert_eq!(finished(&mut live).unwrap(), "Signed in to Live as Maker");
    assert!(live.is_admin());
}

#[test]
fn the_sign_in_is_kept_in_the_vault_and_read_back() {
    let (mut live, vault, _) = account();
    assert_eq!(live.gamertag(), None);
    live.sign_in("Maker", "123-456", "https://live.test").unwrap();
    assert_eq!(live.gamertag().as_deref(), Some("Maker"));
    // What the Keychain holds is one printable word, not a file's JSON.
    let kept = vault.get().unwrap();
    assert!(kept.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    // A new session reads it back as the same account, with its key.
    let mut next = LiveAccount::with(vault.clone(), Arc::new(Fake::default()));
    let again = next.entry().expect("signed in again");
    assert_eq!(again.gamertag, "Maker");
    assert_eq!(again.xuid, live_proto::Xuid(0x9000_0000_0000_0001));
    next.sign_out().unwrap();
    assert_eq!(vault.get(), None);
    assert_eq!(next.gamertag(), None);
}

#[test]
fn a_sign_in_that_cannot_work_is_refused_in_one_line() {
    let (mut live, vault, _) = account();
    assert_eq!(live.sign_in("Maker", "12", "s").unwrap_err(), "The sign-in code is 6 digits");
    assert_eq!(live.sign_in("9 bad", "123456", "s").unwrap_err(), "That gamertag can't be used");
    assert!(live.sign_in("Maker", "654321", "s").unwrap_err().starts_with("Wrong code"));
    assert_eq!(vault.get(), None, "a refused sign-in keeps nothing");
}

#[test]
fn an_upload_needs_a_sign_in() {
    let (mut live, _, fake) = account();
    let e = live.upload("{}", None).unwrap_err();
    assert!(e.starts_with("Sign in to Live first"), "{e}");
    assert!(fake.sent.lock().unwrap().is_empty());
}

pub(crate) fn finished(live: &mut LiveAccount) -> Result<String, String> {
    loop {
        if let Some(line) = live.poll() {
            return line;
        }
        std::thread::yield_now();
    }
}

#[test]
fn a_request_on_its_thread_finishes_at_the_poll() {
    let (mut live, _, fake) = account();
    live.start_sign_in("Maker", "123456", "https://live.test").unwrap();
    assert!(live.busy());
    assert!(live.start_sign_in("Maker", "123456", "s").is_err(), "one request at a time");
    assert_eq!(finished(&mut live).unwrap(), "Signed in to Live as Maker");
    assert!(!live.busy());
    *fake.refuse_with.lock().unwrap() = Some("Live refused: the name may not hold a link".into());
    live.start_upload("{}".into(), None).unwrap();
    assert_eq!(finished(&mut live).unwrap_err(), "Live refused: the name may not hold a link");
}

#[test]
fn a_preview_is_a_png_of_at_most_512_kb() {
    assert!(check_picture(b"\x89PNG\r\n\x1a\nbody").is_ok());
    assert_eq!(check_picture(b"GIF89a").unwrap_err(), "The preview picture is not a PNG");
    let mut big = b"\x89PNG\r\n\x1a\n".to_vec();
    big.resize(MAX_PREVIEW + 1, 0);
    assert_eq!(check_picture(&big).unwrap_err(), "The preview picture is over 512 KB");
}
