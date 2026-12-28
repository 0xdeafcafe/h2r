//! What Studio sends Live and reads back over HTTP besides a Forge map
//! variant: a package with its files (docs/apps/studio/design/package.md,
//! "Sharing"), and Halo 2's playlist file with its entries' map variants
//! (docs/apps/studio/design/playlists.md, "Live"). [`super::LiveClient`]
//! puts the network behind these shapes, so tests run without one.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use content::disc_mark::{self, Way};
use live_hle::account_setup::{self, LocalEntry};
use live_proto::hopper::map_variants::{EntryVariant, Table, VariantsDoc};
use live_proto::hopper::{FULL_HOPPER_QUERY, HALO_2_HOPPER_FILE};
use live_proto::packages::{
    self, PACKAGE_PUBLISHED, PACKAGE_WORDS_SET, PackageAnswer, PackageDocument, PackageId, PackageList,
    PackageSummary, Words,
};
use live_proto::{HALO_2_TITLE_ID, lxm};
use serde::{Deserialize, Serialize};

use crate::app::package_share::Part;

/// How long to wait when Live says to slow down. It takes a burst of 20
/// uploads, then one every two seconds.
const SLOW_DOWN: Duration = Duration::from_millis(2500);
/// How often one request is asked again before its refusal stands.
const TRIES: u32 = 20;

const UNREADABLE: &str = "Live answered something unreadable";

/// A package ready to go: the document Live signs in, and every file it
/// names with its bytes.
#[derive(Clone, Debug)]
pub struct Publish {
    pub document: PackageDocument,
    pub files: Vec<(String, Vec<u8>)>,
}

impl Publish {
    pub(super) fn check_disc(&self, way: Way) -> Result<(), String> {
        let files = self.files.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice()));
        disc_mark::check_package(&self.document.manifest, files, way).map_err(|why| why.to_string())
    }
}

/// A package Live took.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    /// Its `PackageId` on Live.
    pub package_id: String,
    pub name: String,
    /// Whether this share published it (else the same package was there).
    pub created: bool,
    /// The parts of what it says of itself that went, when only those did.
    pub words: Vec<Part>,
}

/// The playlists as Live serves them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Served {
    /// The whole file, Map Pack entries and all.
    pub bytes: Vec<u8>,
    /// The Forge map variants its entries play, which the file can't hold.
    pub table: Table,
}

impl Served {
    /// The file's SHA-256: which playlists these are.
    pub fn hash(&self) -> String {
        content_hash::Sha256::of(&self.bytes).to_string()
    }
}

/// Playlists Live took.
#[derive(Clone, Debug, PartialEq)]
pub struct Replaced {
    /// What Live served until then, to put back.
    pub before: Served,
    /// Why the file is served without its entries' map variants, when only
    /// that second step was refused.
    pub variants: Result<(), String>,
}

/// [`super::LiveClient::replace_playlists`]'s words when the file Live
/// serves is not the one that was looked at.
pub const PLAYLISTS_MOVED: &str =
    "The playlists on Live changed since you read them. Read them again to see what this replaces";

/// Asks until Live stops saying to slow down.
fn patient<T>(
    mut wait: impl FnMut(Duration),
    mut ask: impl FnMut() -> Result<T, Box<ureq::Error>>,
) -> Result<T, Box<ureq::Error>> {
    for _ in 1..TRIES {
        match ask() {
            Err(e) if matches!(*e, ureq::Error::Status(429, _)) => wait(SLOW_DOWN),
            answer => return answer,
        }
    }
    ask()
}

fn refusal(e: Box<ureq::Error>) -> String {
    super::refusal(*e)
}

/// One account's requests to its server.
struct Caller<'a> {
    entry: &'a LocalEntry,
    api: String,
    server_id: String,
    agent: ureq::Agent,
}

impl<'a> Caller<'a> {
    fn of(entry: &'a LocalEntry) -> Result<Self, String> {
        let (api, server_id) = account_setup::discover(&entry.server).map_err(|e| e.to_string())?;
        let agent = ureq::AgentBuilder::new().timeout(super::TIMEOUT).redirects(0).build();
        Ok(Caller { entry, api, server_id, agent })
    }

    /// A request signed for `scope` now: a package's files can take longer
    /// than one token lives.
    fn signed(&self, verb: &str, path: &str, scope: &str) -> ureq::Request {
        let token =
            live_proto::sign::issue_token(&self.entry.key, &self.entry.id, &self.server_id, scope, super::now_s());
        self.agent.request(verb, &format!("{}/{path}", self.api)).set("authorization", &format!("Bearer {token}"))
    }

    fn ask(&self, path: &str) -> Result<ureq::Response, Box<ureq::Error>> {
        patient(std::thread::sleep, || self.signed("GET", path, lxm::READ).call().map_err(Box::new))
    }

    fn get(&self, path: &str) -> Result<ureq::Response, String> {
        self.ask(path).map_err(refusal)
    }

    fn put(&self, path: &str, scope: &str, kind: &str, body: &[u8]) -> Result<ureq::Response, String> {
        patient(std::thread::sleep, || {
            self.signed("PUT", path, scope).set("content-type", kind).send_bytes(body).map_err(Box::new)
        })
        .map_err(refusal)
    }
}

fn read<T: for<'de> Deserialize<'de>>(reply: ureq::Response) -> Result<T, String> {
    let text = reply.into_string().map_err(|_| UNREADABLE.to_owned())?;
    serde_json::from_str(&text).map_err(|_| UNREADABLE.to_owned())
}

/// Puts each file in Live's store, then the signed document that names
/// them. `sent` counts the files as they go. Files Live has already are
/// answered at once, so a share that broke off carries on where it was.
pub(super) fn publish(entry: &LocalEntry, p: &Publish, sent: &AtomicUsize) -> Result<Published, String> {
    // Check the whole batch before the first file goes to the store.
    p.check_disc(Way::Upload)?;
    let live = Caller::of(entry)?;
    for (name, bytes) in &p.files {
        store(&live, bytes).map_err(|e| format!("{name}: {e}"))?;
        sent.fetch_add(1, Ordering::Relaxed);
    }
    let id = p.document.id().map_err(|e| e.to_string())?;
    let jws = signed(entry, &id, PACKAGE_PUBLISHED, &p.document)?;
    let reply = live.put("packages", lxm::CONTENT_WRITE, "application/jose", jws.as_bytes())?;
    let created = reply.status() == 201;
    let name = p.document.manifest.package.name.clone();
    Ok(Published { package_id: id.to_string(), name, created, words: Vec::new() })
}

/// Puts `bytes` in Live's store.
fn store(live: &Caller, bytes: &[u8]) -> Result<(), String> {
    let hash = content_hash::Sha256::of(bytes);
    live.put(&format!("content/{hash}"), lxm::CONTENT_WRITE, "application/octet-stream", bytes).map(|_| ())
}

/// The `kind` event on package `id` that holds `data`, signed by `entry`.
fn signed(entry: &LocalEntry, id: &PackageId, kind: &str, data: &impl Serialize) -> Result<String, String> {
    let data = serde_json::to_value(data).map_err(|e| e.to_string())?;
    let stream = packages::stream(id);
    let event = live_proto::sign::EventBody::at_unix(&entry.key, &entry.id, &stream, kind, data, super::now_s());
    Ok(event.sign(&entry.key))
}

/// Puts the `picture` in Live's store when it is a new one, then has
/// package `id` say `words` of itself.
pub(super) fn reword(
    entry: &LocalEntry,
    id: &PackageId,
    words: &Words,
    picture: Option<&[u8]>,
    sent: &AtomicUsize,
) -> Result<(), String> {
    if let Some(bytes) = picture {
        disc_mark::check("The picture", bytes, Way::Upload).map_err(|why| why.to_string())?;
    }
    let live = Caller::of(entry)?;
    if let Some(bytes) = picture {
        store(&live, bytes).map_err(|e| format!("The picture: {e}"))?;
        sent.fetch_add(1, Ordering::Relaxed);
    }
    let jws = signed(entry, id, PACKAGE_WORDS_SET, words)?;
    live.put(&format!("packages/{id}/words"), lxm::CONTENT_WRITE, "application/jose", jws.as_bytes())?;
    Ok(())
}

/// Every package on Live.
pub(super) fn list(entry: &LocalEntry) -> Result<Vec<PackageSummary>, String> {
    Ok(read::<PackageList>(Caller::of(entry)?.get("packages")?)?.items)
}

/// Package `id` on Live in full; `None` when Live does not have it.
pub(super) fn one(entry: &LocalEntry, id: &PackageId) -> Result<Option<PackageAnswer>, String> {
    match Caller::of(entry)?.ask(&format!("packages/{id}")) {
        Ok(reply) => read(reply).map(Some),
        Err(e) if matches!(*e, ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(refusal(e)),
    }
}

/// The part of `GET /v1/titles/{title}/hopper` that is not in the file.
#[derive(Deserialize)]
struct Hoppers {
    hoppers: Vec<Hopper>,
}

#[derive(Deserialize)]
struct Hopper {
    index: usize,
    records: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    map_variant: Option<EntryVariant>,
}

fn table_of(doc: Hoppers) -> Table {
    let mut out = Table::new();
    for h in doc.hoppers {
        for (j, r) in h.records.into_iter().enumerate() {
            if let Some(v) = r.map_variant {
                out.insert((h.index, j), v.map_id);
            }
        }
    }
    out
}

fn playlists_with(live: &Caller) -> Result<Served, String> {
    use std::io::Read;
    // Without the query the server leaves out the entries on Map Pack maps,
    // and publishing what came back would delete them.
    let path = format!("titles/{HALO_2_TITLE_ID}/files/{HALO_2_HOPPER_FILE}?{FULL_HOPPER_QUERY}");
    let mut bytes = Vec::new();
    let most = live_proto::hopper::MAX_FILE as u64;
    live.get(&path)?.into_reader().take(most + 1).read_to_end(&mut bytes).map_err(|_| UNREADABLE.to_owned())?;
    if bytes.len() as u64 > most {
        return Err(UNREADABLE.to_owned());
    }
    let table = table_of(read(live.get(&format!("titles/{HALO_2_TITLE_ID}/hopper"))?)?);
    Ok(Served { bytes, table })
}

/// The playlists Live serves.
pub(super) fn playlists(entry: &LocalEntry) -> Result<Served, String> {
    playlists_with(&Caller::of(entry)?)
}

/// Serves `next` in place of the playlists whose hash is `seen`; refused
/// when Live serves others by now.
pub(super) fn replace_playlists(entry: &LocalEntry, seen: &str, next: &Served) -> Result<Replaced, String> {
    let live = Caller::of(entry)?;
    let before = playlists_with(&live)?;
    if before.hash() != seen {
        return Err(PLAYLISTS_MOVED.to_owned());
    }
    live.put(
        &format!("titles/{HALO_2_TITLE_ID}/files/{HALO_2_HOPPER_FILE}"),
        lxm::TITLES_WRITE,
        "application/octet-stream",
        &next.bytes,
    )?;
    let doc = serde_json::to_vec(&VariantsDoc::of(&next.bytes, &next.table)).map_err(|e| e.to_string())?;
    let variants = live
        .put(&format!("titles/{HALO_2_TITLE_ID}/hopper/map-variants"), lxm::TITLES_WRITE, "application/json", &doc)
        .map(|_| ());
    Ok(Replaced { before, variants })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slow() -> Box<ureq::Error> {
        Box::new(ureq::Error::Status(429, ureq::Response::new(429, "Too Many Requests", "").unwrap()))
    }

    #[test]
    fn a_long_share_waits_while_live_says_to_slow_down() {
        let (mut asked, mut waits) = (0, Vec::new());
        let answer = patient(
            |d| waits.push(d),
            || {
                asked += 1;
                if asked < 4 { Err(slow()) } else { Ok(asked) }
            },
        );
        assert_eq!(answer.unwrap(), 4);
        assert_eq!(waits, [SLOW_DOWN; 3]);

        // It gives up in the end, and asks once for any other refusal.
        let mut asked = 0;
        assert!(patient(|_| (), || { asked += 1; Err::<(), _>(slow()) }).is_err());
        assert_eq!(asked, TRIES);
        let mut asked = 0;
        let gone = || Box::new(ureq::Error::Status(410, ureq::Response::new(410, "Gone", "").unwrap()));
        assert!(patient(|_| (), || { asked += 1; Err::<(), _>(gone()) }).is_err());
        assert_eq!(asked, 1);
    }

    #[test]
    fn the_entries_map_variants_are_read_by_playlist_and_place() {
        let id = "ab".repeat(32);
        let doc = serde_json::json!({"hoppers": [
            {"index": 0, "records": [{"id": 1}]},
            {"index": 3, "records": [{"id": 1}, {"id": 2, "map_variant": {
                "map_id": id, "id": "v", "name": "Castle", "base_map": "midship", "available": true}}]},
        ], "position": 4});
        let table = table_of(serde_json::from_value(doc).unwrap());
        assert_eq!(table.keys().copied().collect::<Vec<_>>(), [(3, 1)]);
        assert_eq!(table[&(3, 1)].to_string(), id);
    }
}
