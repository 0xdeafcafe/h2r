//! What passes between Studio and Live, however the request is made: with
//! h2studio's own key ([`super::LiveClient`]), or by the page Studio is on,
//! as the account the site has signed in (`browser.rs`).

use content::disc_mark::{self, Way};
use live_proto::Xuid;
use live_proto::hopper::map_variants::{EntryVariant, Table};
use live_proto::packages::{PackageAnswer, PackageDocument, PackageId, PackageSummary, Words};
use serde::Deserialize;

use crate::app::package_share::{Part, Says, named, newer_words};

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

impl Published {
    /// How a share that Live took is told.
    pub(super) fn told(&self) -> String {
        if !self.words.is_empty() {
            format!("Live has the new {} of {}", named(&self.words), self.name)
        } else if self.created {
            format!("{} is on Live", self.name)
        } else {
            format!("{} is on Live already, with nothing new in it", self.name)
        }
    }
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

/// What a replace says when the file Live serves is not the one that was
/// looked at. The page's `liveDesk.ts` has the same words (`MOVED`).
pub const PLAYLISTS_MOVED: &str =
    "The playlists on Live changed since you read them. Read them again to see what this replaces";

/// The part of `GET /v1/titles/{title}/hopper` that is not in the file.
#[derive(Deserialize)]
pub(super) struct Hoppers {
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

impl Hoppers {
    /// The map variants of its entries, by playlist and place.
    pub(super) fn table(self) -> Table {
        let mut out = Table::new();
        for h in self.hoppers {
            for (j, r) in h.records.into_iter().enumerate() {
                if let Some(v) = r.map_variant {
                    out.insert((h.index, j), v.map_id);
                }
            }
        }
        out
    }
}

/// What Live has of packages.
#[derive(Clone, Debug, Default)]
pub struct Listed {
    /// Every package it lists.
    pub items: Vec<PackageSummary>,
    /// The package looked at when the list was read, by its id on Live.
    pub(super) looked: Option<PackageId>,
    /// What Live's own copy of that one says of itself. `None` when the
    /// account has not shared it.
    pub(super) says: Option<Says>,
}

impl Listed {
    pub(super) fn has(&self, id: &PackageId, who: Xuid) -> bool {
        self.items.iter().any(|p| p.id == *id && p.publisher.xuid == who)
    }

    /// What Live's copy of package `id` says of itself, when it was read.
    pub fn says_of(&self, id: &PackageId) -> Option<&Says> {
        self.says.as_ref().filter(|_| self.looked.as_ref() == Some(id))
    }
}

/// What a share comes to, once Live's copy of the same contents is read.
pub(super) enum Next<'a> {
    /// All of it goes: the files, then the document.
    Publish,
    /// Only these words, and the bytes of their picture when Live has
    /// another.
    Words { words: Words, picture: Option<&'a [u8]>, newer: Vec<Part> },
    /// Nothing: Live has it as it is.
    Nothing(Published),
}

/// The parts of what `p` says that are newer than `had`, Live's copy of the
/// same contents, and that copy's name. `None` when `who` has not shared them.
fn newer_than(had: Option<PackageAnswer>, who: Xuid, p: &Publish) -> Option<(Vec<Part>, String)> {
    let had = had.filter(|had| had.package.publisher.xuid == who)?;
    let here = Says::of(&p.document.manifest, &p.document.lock);
    Some((here.other_than(&Says::of(&had.manifest, &had.lock)), had.package.name))
}

/// Publishes `p` unless `who` shared the same contents already: then nothing
/// goes, and other words here than there are refused. Those are [`rewords`]'s.
pub(super) fn shares<'a>(had: Option<PackageAnswer>, who: Xuid, p: &'a Publish, id: &PackageId) -> Result<Next<'a>, String> {
    let Some((newer, name)) = newer_than(had, who, p) else { return Ok(Next::Publish) };
    if !newer.is_empty() {
        return Err(newer_words(&newer));
    }
    Ok(Next::Nothing(Published { package_id: id.to_string(), name, created: false, words: Vec::new() }))
}

/// The title, description and picture of `p` that are newer here than on
/// Live: the words as one document, and the picture's file when that is one
/// of them. Nothing goes when none is.
pub(super) fn rewords<'a>(had: Option<PackageAnswer>, who: Xuid, p: &'a Publish, id: &PackageId) -> Result<Next<'a>, String> {
    let Some((mut newer, name)) = newer_than(had, who, p) else {
        return Err("Live does not have it as it is here. Share it to send what is in it too.".into());
    };
    newer.retain(|part| part.goes());
    if newer.is_empty() {
        return Ok(Next::Nothing(Published { package_id: id.to_string(), name, created: false, words: newer }));
    }
    let words = p.document.words();
    let picture = match words.picture.as_ref().filter(|_| newer.contains(&Part::Picture)) {
        Some(picture) => match p.files.iter().find(|(file, _)| *file == picture.file) {
            Some((_, bytes)) => Some(bytes.as_slice()),
            None => return Err(format!("{} is not in the package", picture.file)),
        },
        None => None,
    };
    Ok(Next::Words { words, picture, newer })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entries_map_variants_are_read_by_playlist_and_place() {
        let id = "ab".repeat(32);
        let doc = serde_json::json!({"hoppers": [
            {"index": 0, "records": [{"id": 1}]},
            {"index": 3, "records": [{"id": 1}, {"id": 2, "map_variant": {
                "map_id": id, "id": "v", "name": "Castle", "base_map": "midship", "available": true}}]},
        ], "position": 4});
        let table = serde_json::from_value::<Hoppers>(doc).unwrap().table();
        assert_eq!(table.keys().copied().collect::<Vec<_>>(), [(3, 1)]);
        assert_eq!(table[&(3, 1)].to_string(), id);
    }
}
