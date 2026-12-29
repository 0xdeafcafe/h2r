//! Sharing a package through Live (docs/apps/studio/design/package.md,
//! "Sharing"). [`check`] says, before anything is sent, everything that
//! keeps a package here and everything worth knowing about it, in words.
//! What passes goes to [`super::live_account::LiveClient::publish`].
//!
//! Live runs its own check over what arrives
//! (`live_proto::packages::check`). [`check`] runs the same one last, so
//! what Live would refuse is said here first where this machine can know it.
//! The operator's list of retail files, what an admin took down and which
//! accounts may share models are Live's alone.
//!
//! A `PackageId` leaves out what a package says of itself: its title,
//! description, picture and credit ([`Says`]). A package with other words
//! here than on Live is [`OnLive::Words`], not the same one. The title,
//! description and picture go up on their own
//! ([`App::share_words_start`]). The credit does not: Live keeps the one the
//! package was shared with, under an admin's.

use std::collections::BTreeMap;
use std::path::Path;

use ::workspace::{Finding, Loaded, check_package, forbidden_files, store_findings};
use content::disc_mark::{self, Way};
use live_proto::Xuid;
use live_proto::packages::{self, FileState, Holdings, Lock, MODEL_KINDS, Manifest, PackageDocument, PackageSummary};
use serde_json::{Value, json};

use super::App;
use super::kept_read::Kept;
#[cfg(feature = "native")]
use super::live_account::Published;
use super::live_account::{Listed, Publish, SIGN_IN_FIRST};
use super::package_doc::{archive, loaded_local};
use super::patch_store::{SCRATCH, UNSORTED_OFF};

/// Where a package built from the disc stays.
fn stays() -> &'static str {
    if cfg!(feature = "native") {
        host_shell::words::fixed("Studio can't make its recipe yet, so it stays on this Mac.")
    } else {
        "Studio can't make its recipe yet, so it stays in this browser."
    }
}

/// What puts a [`Said`] right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Sign in to Live.
    SignIn,
    /// Save the open edits.
    Save,
    /// The item at this place in the package.
    Item(usize),
    /// The package's name, picture, description or credit.
    Words,
}

impl Fix {
    fn word(self) -> &'static str {
        match self {
            Fix::SignIn => "sign_in",
            Fix::Save => "save",
            Fix::Item(_) => "item",
            Fix::Words => "words",
        }
    }
}

/// One thing the check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Said {
    /// Whether it keeps the package from being shared.
    pub stops: bool,
    pub words: String,
    pub fix: Option<Fix>,
}

impl Said {
    fn json(&self) -> Value {
        json!({
            "stops": self.stops,
            "words": self.words,
            "fix": self.fix.map(Fix::word),
            "item": match self.fix { Some(Fix::Item(i)) => Some(i), _ => None },
        })
    }
}

/// A part of what a package says of itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Title,
    Description,
    Picture,
    Credit,
}

impl Part {
    /// Whether it goes to Live without sharing the package again.
    pub fn goes(self) -> bool {
        self != Part::Credit
    }

    pub fn word(self) -> &'static str {
        match self {
            Part::Title => "title",
            Part::Description => "description",
            Part::Picture => "picture",
            Part::Credit => "credit",
        }
    }
}

/// What a package says of itself, which its `PackageId` leaves out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Says {
    title: String,
    description: String,
    /// The picture's hash: the same picture under another name is the same.
    picture: Option<content_hash::Sha256>,
    credit: content::package::Credit,
}

impl Says {
    pub fn of(manifest: &Manifest, lock: &Lock) -> Self {
        let p = &manifest.package;
        Says {
            title: p.name.trim().to_owned(),
            description: p.description.as_deref().unwrap_or_default().trim().to_owned(),
            picture: p.image.as_ref().and_then(|file| lock.files.get(file)).copied(),
            credit: manifest.credit.clone(),
        }
    }

    /// The parts that are not as `live` has them.
    pub fn other_than(&self, live: &Says) -> Vec<Part> {
        [
            (Part::Title, self.title != live.title),
            (Part::Description, self.description != live.description),
            (Part::Picture, self.picture != live.picture),
            (Part::Credit, self.credit != live.credit),
        ]
        .into_iter()
        .filter_map(|(part, other)| other.then_some(part))
        .collect()
    }
}

/// The button that sends what is newer here of what a package says.
pub const UPDATE: &str = "Update on Live";
/// Why **Share** is off when only a package's credit is newer here.
pub const CREDIT_STAYS: &str = "Live keeps the credit a package was shared with";

/// `parts` in a sentence: "title, description and picture".
pub fn named(parts: &[Part]) -> String {
    let names: Vec<&str> = parts.iter().map(|p| p.word()).collect();
    match names.as_slice() {
        [] => "words".to_owned(),
        [one] => (*one).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// `parts` are newer here, and how each gets to Live.
pub fn newer_words(parts: &[Part]) -> String {
    let (go, stay): (Vec<Part>, Vec<Part>) = parts.iter().copied().partition(|p| p.goes());
    let newer = |parts: &[Part]| {
        format!("Its {} {} newer here.", named(parts), if parts.len() == 1 { "is" } else { "are" })
    };
    let mut said = Vec::new();
    if !go.is_empty() {
        said.push(format!("{} {UPDATE} sends only {}.", newer(&go), if go.len() == 1 { "that" } else { "those" }));
    }
    if !stay.is_empty() {
        said.push(format!("{} {CREDIT_STAYS}. The next share that changes what is in it takes it along.", newer(&stay)));
    }
    said.join(" ")
}

/// How a package is shared.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Form {
    /// As its files.
    #[default]
    Files,
    /// As the recipe others build it from with their own disc
    /// ([`recipe_of`]).
    Recipe,
}

/// What [`check`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Check {
    pub id: String,
    pub name: String,
    pub form: Form,
    /// The `PackageId` it has on Live: the same files make the same one.
    pub package_id: Option<String>,
    /// What it says of itself here.
    pub says: Says,
    pub files: usize,
    pub bytes: u64,
    pub said: Vec<Said>,
    /// Findings by manifest item source. A finding about an input also
    /// appears under the source of each item that uses it.
    pub file_findings: BTreeMap<String, Vec<Said>>,
    /// The gamertag it is shared as.
    pub who: Option<String>,
    /// Why the page does not give out its file.
    #[cfg(not(feature = "native"))]
    pub(crate) export_off: Option<String>,
}

impl Check {
    fn stop(&mut self, words: impl Into<String>, fix: Option<Fix>) {
        self.say(true, words.into(), fix);
    }

    fn note(&mut self, words: impl Into<String>, fix: Option<Fix>) {
        self.say(false, words.into(), fix);
    }

    fn say(&mut self, stops: bool, words: String, fix: Option<Fix>) {
        if !self.said.iter().any(|s| s.words == words) {
            self.said.push(Said { stops, words, fix });
        }
    }

    fn stop_file(&mut self, manifest: &Manifest, file: &str, words: String) {
        let mut fix = None;
        for (index, item) in manifest.items.iter().enumerate() {
            if !item.files().any(|name| name == file) {
                continue;
            }
            fix.get_or_insert(Fix::Item(index));
            self.record_file(item.source.as_deref(), &words, index);
        }
        self.stop(words, fix);
    }

    fn stop_item(&mut self, manifest: &Manifest, index: usize, words: String) {
        self.record_file(manifest.items.get(index).and_then(|item| item.source.as_deref()), &words, index);
        self.stop(words, Some(Fix::Item(index)));
    }

    fn record_file(&mut self, source: Option<&str>, words: &str, index: usize) {
        if let Some(source) = source {
            let findings = self.file_findings.entry(source.to_owned()).or_default();
            if !findings.iter().any(|said| said.words == words && said.fix == Some(Fix::Item(index))) {
                findings.push(Said { stops: true, words: words.to_owned(), fix: Some(Fix::Item(index)) });
            }
        }
    }

    pub fn stops(&self) -> impl Iterator<Item = &Said> {
        self.said.iter().filter(|s| s.stops)
    }

    /// Why it can't be shared, one reason a line.
    pub fn refusal(&self) -> Option<String> {
        let all: Vec<&str> = self.stops().map(|s| s.words.as_str()).collect();
        (!all.is_empty()).then(|| all.join("\n"))
    }

    /// [`Self::package_id`] as Live's lists have it.
    pub fn live_id(&self) -> Option<packages::PackageId> {
        self.package_id.as_deref()?.parse().ok()
    }

    /// `package.share.check`'s answer.
    pub fn json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "ready": self.stops().next().is_none(),
            "form": match self.form { Form::Files => "files", Form::Recipe => "recipe" },
            "package_id": self.package_id,
            "files": self.files,
            "bytes": self.bytes,
            "gamertag": self.who,
            "said": self.said.iter().map(Said::json).collect::<Vec<_>>(),
            "file_findings": self.file_findings.iter().map(|(source, findings)| {
                (source.clone(), Value::Array(findings.iter().map(Said::json).collect()))
            }).collect::<serde_json::Map<String, Value>>(),
        })
    }
}

/// The recipe `loaded` can be shared as: the same package holding how each
/// thing built from the disc is made instead of the thing itself, so that
/// others build it from their own disc. `None` when there is none, and a
/// package built from the disc then stays here.
///
/// The seam for shared recipes: nothing writes a recipe yet. Once
/// something does, this returns it; the check, the share and the page all
/// read [`Check::form`] and need no change.
pub fn recipe_of(_loaded: &Loaded) -> Option<Loaded> {
    None
}

/// Live's own answers where only Live has them: taken as good here, and
/// said by Live when they are not.
struct Unknown;

impl Holdings for Unknown {
    fn is_retail(&self, _: &content_hash::Sha256) -> bool {
        false
    }
    fn file(&self, _: &content_hash::Sha256) -> FileState {
        FileState::Stored
    }
    fn model_uploads(&self, _: Xuid) -> bool {
        true
    }
}

/// Whether package `id` under `data` can be shared by `who`, and what goes
/// when it can. `store` is the tag store, whose files are never shared;
/// `unsaved` is how many open edits would go to this package.
pub fn check(data: &Path, store: &Path, id: &str, who: Option<(&str, Xuid)>, unsaved: usize) -> (Check, Option<Publish>) {
    crate::perf::reads_files("the check before sharing");
    let mut c = Check { id: id.to_owned(), name: id.to_owned(), who: who.map(|w| w.0.to_owned()), ..Check::default() };
    let (mut loaded, dir) = match loaded_local(data, id) {
        Ok(found) => found,
        Err(e) => {
            if !unread_sources(data, id, &mut c) {
                c.stop(e.to_string(), None);
            }
            return (c, None);
        }
    };
    c.name = loaded.package.manifest.package.name.clone();
    if id == SCRATCH {
        c.stop(UNSORTED_OFF, None);
    }
    if loaded.package.manifest.items.is_empty() {
        c.stop("There is nothing in it yet.", None);
    }
    if loaded.files.iter().any(|(path, bytes)| {
        path.ends_with(".provenance.json")
            && provenance_has_halo(bytes)
    }) {
        c.note("Contains art made from a Halo picture.", None);
    }
    let manifest = &loaded.package.manifest;
    let marked: Vec<_> = archive::marked_files(&loaded).collect();
    let patches = ::workspace::patches::FILE;
    let marked_patches = !loaded.files.contains_key(patches)
        && hostfs::read(dir.join(patches)).is_ok_and(|bytes| disc_mark::holds(&bytes));
    if manifest.package.built_from_disc || !marked.is_empty() || marked_patches {
        match recipe_of(&loaded) {
            Some(recipe) => {
                loaded = recipe;
                c.form = Form::Recipe;
            }
            None => {
                let refusal = |name| disc_mark::Refused { name, way: Way::Publish }.to_string();
                if manifest.package.built_from_disc {
                    c.stop(refusal(c.name.clone()), None);
                }
                for file in marked {
                    c.stop_file(manifest, file, refusal(format!("{file} in {}", c.name)));
                }
                if marked_patches {
                    c.stop(refusal(format!("{patches} in {}", c.name)), None);
                }
                c.note(stays(), None);
            }
        }
    }
    let manifest = &loaded.package.manifest;
    for what in forbidden_files(&dir) {
        let words = format!("{what}. A package can't hold it.");
        if let Some((file, _)) = what.split_once(": ") {
            c.stop_file(manifest, file, words);
        } else {
            c.stop(words, None);
        }
    }
    for f in store_findings(store, &loaded) {
        let file = f.file.as_deref().unwrap_or("A file");
        c.stop_file(manifest, file, format!("{file} is one of the game's own files, so it can't be shared."));
    }
    for f in check_package(&loaded) {
        let words = finding_words(&f);
        if let Some(index) = f.item {
            c.stop_item(manifest, index, words);
        } else {
            c.stop(words, None);
        }
    }

    for (i, item) in manifest.items.iter().enumerate() {
        if packages::FIRST_PARTY_KINDS.contains(&item.kind) {
            c.stop_item(manifest, i, format!("Item {} is one only the built-in packages hold.", i + 1));
        }
    }
    let models = manifest.items.iter().filter(|i| MODEL_KINDS.contains(&i.kind)).count();
    if models > 0 {
        let what = if models == 1 { "a model or animation" } else { "models or animations" };
        c.note(format!("It has {what} in it. Live takes those only from accounts an admin approved."), None);
    }

    let document =
        PackageDocument { manifest: manifest.clone(), lock: loaded.package.lock.clone(), credit: None };
    c.says = Says::of(&document.manifest, &document.lock);
    c.files = loaded.files.len();
    c.bytes = loaded.files.values().map(|b| b.len() as u64).sum();
    match document.id() {
        Ok(package) => {
            c.package_id = Some(package.to_string());
            // What is said already is said better above.
            if c.refusal().is_none()
                && let Err(why) = packages::check(&document, &packages::stream(&package), who.map_or(Xuid(0), |w| w.1), &Unknown)
            {
                c.stop(sentence(&why.to_string()), Some(Fix::Words));
            }
        }
        Err(why) => c.stop(sentence(&why.to_string()), None),
    }
    if who.is_none() {
        c.stop(format!("{SIGN_IN_FIRST}."), Some(Fix::SignIn));
    }

    if unsaved > 0 {
        c.note(
            format!("{} not saved yet, and won't be in it.", if unsaved == 1 { "1 edit is".to_owned() } else { format!("{unsaved} edits are") }),
            Some(Fix::Save),
        );
    }
    let p = &document.manifest.package;
    if p.image.is_none() {
        c.note("It has no picture.", Some(Fix::Words));
    }
    if p.description.as_deref().is_none_or(|d| d.trim().is_empty()) {
        c.note("It has no description.", Some(Fix::Words));
    }
    if document.credit().is_none() {
        c.note("It doesn't say who made it.", Some(Fix::Words));
    }
    if let Some(words) = needs_too(data, &p.requires) {
        c.note(words, None);
    }

    let ready = c.refusal().is_none();
    let files = loaded.files;
    (c, ready.then(|| Publish { document, files: files.into_iter().collect() }))
}

/// Loading stops at the first unreadable file. Recover the manifest's
/// source keys so the Files page can show which items need repair.
fn unread_sources(data: &Path, id: &str, check: &mut Check) -> bool {
    use content::package::{MANIFEST_FILE, valid_slug};
    use hostfs::PathExt;

    if !valid_slug(id) {
        return false;
    }
    let dir = data.join(::workspace::PACKAGES_DIR).join(id);
    let Some(manifest) = hostfs::read_to_string(dir.join(MANIFEST_FILE))
        .ok()
        .and_then(|text| Manifest::from_toml(&text).ok())
        .filter(|manifest| manifest.package.id == id)
    else {
        return false;
    };
    check.name.clone_from(&manifest.package.name);
    for file in manifest.items.iter().flat_map(|item| item.files()) {
        if !dir.join(file).fs_is_file() {
            check.stop_file(&manifest, file, format!("The package has no file {file}."));
        }
    }
    !check.file_findings.is_empty()
}

/// Whether the record beside a picture says it was made from one of Halo's.
pub(crate) fn provenance_has_halo(bytes: &[u8]) -> bool {
    serde_json::from_slice::<Value>(bytes).is_ok_and(|v| v["made_from_halo_picture"] == true)
}

/// What is said of the packages of `ids` that don't come with the game.
#[cfg(feature = "native")]
fn needs_too(_data: &Path, ids: &[String]) -> Option<String> {
    if ids.is_empty() {
        return None;
    }
    let (baked, _) = boot::packages::baked();
    let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| !baked.iter().any(|l| l.package.name() == *id)).collect();
    (!ids.is_empty()).then(|| format!("It needs {} too. Share those as well.", ids.join(", ")))
}

/// The page does not have the game's own packages, so it tells the ones it
/// keeps from the ones it cannot place.
#[cfg(not(feature = "native"))]
fn needs_too(data: &Path, ids: &[String]) -> Option<String> {
    let (here, elsewhere): (Vec<&str>, Vec<&str>) =
        ids.iter().map(String::as_str).partition(|id| super::package_doc::local_dir(data, id).is_ok());
    let mut said = Vec::new();
    if !here.is_empty() {
        said.push(format!("It needs {} too. Share those as well.", here.join(", ")));
    }
    if !elsewhere.is_empty() {
        said.push(format!("It needs {}, which this browser does not have. Share what does not come with the game as well.", elsewhere.join(", ")));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

fn finding_words(f: &Finding) -> String {
    let what = sentence(&f.what);
    match (&f.file, f.item) {
        (Some(file), _) => format!("{file}: {what}"),
        (None, Some(i)) => format!("Item {}: {what}", i + 1),
        (None, None) => what,
    }
}

/// `s` as a sentence of its own.
fn sentence(s: &str) -> String {
    let mut chars = s.trim().chars();
    let first = chars.next().map(|c| c.to_uppercase().collect::<String>()).unwrap_or_default();
    let all = first + chars.as_str();
    if all.ends_with(['.', '!', '?']) { all } else { all + "." }
}

/// What Live has of a package its owner shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OnLive {
    Nothing,
    /// The package as it is here, shared at this time.
    Same { at: String },
    /// What is in it is as it is here, shared at this time, and these parts
    /// of what it says are newer here.
    Words { at: String, newer: Vec<Part> },
    /// Only older ones: the last at this time, and how many there are.
    Older { at: String, count: usize },
}

impl OnLive {
    /// What `live` has of the package `here` that `who` shares. `None` when
    /// Live lists the same contents and what it says of them is not read.
    pub fn of(live: &Listed, who: Xuid, here: &Check) -> Option<Self> {
        let mine: Vec<&PackageSummary> =
            live.items.iter().filter(|p| p.publisher.xuid == who && p.slug == here.id).collect();
        let id = here.live_id();
        if let Some(same) = mine.iter().find(|p| Some(p.id) == id) {
            let newer = here.says.other_than(live.says_of(&same.id)?);
            let at = same.published_at.clone();
            return Some(if newer.is_empty() { OnLive::Same { at } } else { OnLive::Words { at, newer } });
        }
        Some(match mine.iter().max_by_key(|p| p.position) {
            Some(last) => OnLive::Older { at: last.published_at.clone(), count: mine.len() },
            None => OnLive::Nothing,
        })
    }

    pub fn words(&self) -> String {
        let day = |at: &str| at.get(..10).unwrap_or(at).to_owned();
        match self {
            OnLive::Nothing => "Not on Live.".to_owned(),
            OnLive::Same { at } => format!("On Live as it is here, since {}.", day(at)),
            OnLive::Words { newer, .. } => newer_words(newer),
            OnLive::Older { at, count: 1 } => {
                format!("Live has an older one, from {}. Sharing adds this one beside it.", day(at))
            }
            OnLive::Older { at, count } => {
                format!("Live has {count} older ones, the last from {}. Sharing adds this one beside them.", day(at))
            }
        }
    }

    fn json(&self) -> Value {
        match self {
            OnLive::Nothing => json!({"on_live": "nothing", "words": self.words()}),
            OnLive::Same { at } => json!({"on_live": "same", "at": at, "words": self.words()}),
            OnLive::Words { at, newer } => {
                let parts: Vec<_> = newer.iter().map(|p| p.word()).collect();
                json!({"on_live": "words", "at": at, "newer": parts, "words": self.words()})
            }
            OnLive::Older { at, count } => {
                json!({"on_live": "older", "at": at, "count": count, "words": self.words()})
            }
        }
    }
}

/// Why the page does not give out the file of package `id`.
#[cfg(not(feature = "native"))]
fn export_off(data: &Path, id: &str) -> Option<String> {
    if id == SCRATCH {
        return Some(UNSORTED_OFF.to_owned());
    }
    archive::exportable(data, None, id).err().map(|why| why.to_string())
}

/// The page's last [`check`], and what it was over.
#[derive(Default)]
pub struct Share {
    seen: Kept<Stamp, Check>,
}

/// What a check depends on: the package, its revision, the packages
/// (`App::packages_written`), the account and the unsaved edits.
type Stamp = (String, u64, u64, Option<Xuid>, usize);

impl App {
    /// The open edits that would go to package `id`.
    fn unsaved_for(&self, id: &str) -> usize {
        let to = self.edit_target().unwrap_or_else(|| SCRATCH.to_owned());
        if to == id { self.unsaved_count() } else { 0 }
    }

    /// [`check`] for the signed-in account.
    pub fn share_check(&mut self, id: &str) -> (Check, Option<Publish>) {
        let who = self.live_account.entry().map(|e| (e.gamertag.clone(), e.xuid));
        let unsaved = self.unsaved_for(id);
        check(&self.data_root(), &self.tags_root(), id, who.as_ref().map(|(g, x)| (g.as_str(), *x)), unsaved)
    }

    /// The open package's check for its page, done again on a thread when
    /// something it reads has changed: until then the last one, or none
    /// before the package's first.
    pub(crate) fn share_shown(&mut self, id: &str) -> Option<Check> {
        // Who is signed in is one of the things it says.
        #[cfg(not(feature = "native"))]
        if self.live_account.standing() == super::live_account::Standing::Asking {
            return None;
        }
        let who = self.live_account.entry().map(|e| (e.gamertag.clone(), e.xuid));
        let unsaved = self.unsaved_for(id);
        let stamp = (id.to_owned(), self.package_document.revision, self.packages_written(), who.as_ref().map(|w| w.1), unsaved);
        let (data, store, aside) = (self.data_root(), self.tags_root(), self.reads_kept_aside());
        let package = id.to_owned();
        let read = || move || {
            let (found, _) = check(&data, &store, &package, who.as_ref().map(|(g, x)| (g.as_str(), *x)), unsaved);
            #[cfg(not(feature = "native"))]
            let found = Check { export_off: export_off(&data, &package), ..found };
            found
        };
        let (of, seen) = self.package_share.seen.get(&stamp, aside, read)?;
        (of.0 == id).then(|| Check::clone(seen))
    }

    /// `package.share`: waits for Live's answer.
    #[cfg(feature = "native")]
    pub fn share_now(&mut self, id: &str) -> Result<Published, String> {
        let (c, ready) = self.share_check(id);
        let publish = ready.ok_or_else(|| c.refusal().unwrap_or_default())?;
        self.live_account.publish(id, &publish)
    }

    /// The page's **Share**: starts it on a thread.
    pub(crate) fn share_start(&mut self, id: &str) {
        let (c, ready) = self.share_check(id);
        let started = ready
            .ok_or_else(|| c.refusal().unwrap_or_default())
            .and_then(|publish| self.live_account.start_publish(id, publish));
        match started {
            Ok(()) => self.info(format!("Sharing {}", c.name)),
            Err(why) => self.error(why),
        }
    }

    /// `package.share.words`: sends the title, description and picture that
    /// are newer here than on Live, and waits for its answer.
    #[cfg(feature = "native")]
    pub fn share_words_now(&mut self, id: &str) -> Result<Published, String> {
        let (c, ready) = self.share_check(id);
        let publish = ready.ok_or_else(|| c.refusal().unwrap_or_default())?;
        self.live_account.reword(id, &publish)
    }

    /// The page's **Update on Live**: starts that on a thread.
    pub(crate) fn share_words_start(&mut self, id: &str) {
        let (c, ready) = self.share_check(id);
        let started = ready
            .ok_or_else(|| c.refusal().unwrap_or_default())
            .and_then(|publish| self.live_account.start_reword(id, publish));
        match started {
            Ok(()) => self.info(format!("Updating {} on Live", c.name)),
            Err(why) => self.error(why),
        }
    }

    /// What Live has of the package `here`, from what was read already;
    /// `None` when signed out or before the answer is in.
    pub(crate) fn on_live(&self, here: &Check) -> Option<OnLive> {
        let who = self.live_account.entry_ref()?.xuid;
        let live = self.live_account.packages.as_ref()?.as_ref().ok()?;
        OnLive::of(live, who, here)
    }

    /// `package.shared`: reads Live's list again.
    #[cfg(feature = "native")]
    pub fn shared(&mut self, id: &str) -> Result<Value, String> {
        let (c, _) = self.share_check(id);
        self.live_account.read_packages(c.live_id())?;
        let on = self.on_live(&c).unwrap_or(OnLive::Nothing);
        let mut v = on.json();
        v["id"] = json!(id);
        v["package_id"] = json!(c.package_id);
        Ok(v)
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "package_share_tests.rs"]
pub(crate) mod tests;
