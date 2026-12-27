//! Package sources open before a map contains the tag they make.
use std::{fs, io::Write, path::Path};

use super::*;
use crate::app::shell::Dest;
use crate::app::{audition::Clip, sound_import};

#[derive(Clone, Debug, PartialEq)]
pub enum CreateAsset {
    Copy {
        asset: String,
        to: Option<String>,
    },
    Sound {
        file: PathBuf,
        tag: String,
        class: Option<String>,
    },
    Model {
        file: PathBuf,
        tag: String,
    },
    Tag {
        group: map::FourCC,
        path: String,
        maps: Maps,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum NewTagScope {
    Repository,
    Map(String),
    Screens,
    Hud(String),
}

impl NewTagScope {
    pub fn maps(&self) -> Maps {
        match self {
            Self::Repository => Maps::default(),
            Self::Map(map) | Self::Hud(map) => Maps::Names(vec![map.clone()]),
            Self::Screens => Maps::Scope(MapScope::Mainmenu),
        }
    }

    pub fn groups(&self) -> impl Iterator<Item = map::FourCC> {
        tag_groups().filter(|group| match self {
            Self::Repository | Self::Map(_) => true,
            Self::Screens => matches!(&group.0, b"wgit" | b"wgtz" | b"wigl"),
            Self::Hud(_) => matches!(&group.0, b"nhdt" | b"hudg"),
        })
    }

    /// The type and path a New tag of this scope starts on when its
    /// context names neither.
    fn start(&self) -> (map::FourCC, &'static str) {
        match self {
            Self::Repository | Self::Map(_) => (map::FourCC(*b"ligh"), ""),
            Self::Screens => (map::FourCC(*b"wgit"), "ui\\screens\\"),
            Self::Hud(_) => (map::FourCC(*b"nhdt"), "ui\\hud\\"),
        }
    }

    /// Where its tags apply, as New tag says it.
    pub fn label(&self) -> &str {
        match self {
            Self::Repository => "All scenarios",
            Self::Map(map) | Self::Hud(map) => map,
            Self::Screens => "Main menu",
        }
    }

    /// The scopes New tag offers under **Applies to** when it opens on this
    /// one: every scenario or one map for a data tag (this map, and the one
    /// loaded), this one alone for a screen or HUD tag.
    pub fn choices(&self, loaded: Option<&str>) -> Vec<NewTagScope> {
        match self {
            Self::Screens | Self::Hud(_) => vec![self.clone()],
            Self::Repository | Self::Map(_) => {
                let mut out = vec![Self::Repository];
                if let Self::Map(map) = self {
                    out.push(Self::Map(map.clone()));
                }
                if let Some(map) = loaded
                    && !out.contains(&Self::Map(map.to_owned()))
                {
                    out.push(Self::Map(map.to_owned()));
                }
                out
            }
        }
    }

    /// A choice under **Applies to**: `All scenarios`, `alpha only`.
    pub fn choice_label(&self) -> String {
        match self {
            Self::Map(map) => format!("{map} only"),
            other => other.label().to_owned(),
        }
    }
}

/// What an entry point knows when it opens New tag
/// ([`App::open_new_tag`]): the local package in front, and the folder and
/// type of the tag it was opened beside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct NewTagContext {
    pub package: Option<String>,
    /// A folder such as `objects\weapons\`, ending in `\`.
    pub folder: Option<String>,
    pub group: Option<map::FourCC>,
}

impl NewTagContext {
    /// The folder and type of the tag `address` names (`tag:<group>:<path>`,
    /// an `@map` or `#part` after it too); nothing for another address.
    pub fn of_tag(address: &str) -> Self {
        let Ok(crate::app::graph::Address::Tag { key, .. }) = crate::app::graph::Address::parse(address) else {
            return Self::default();
        };
        let folder = key.path.rsplit_once('\\').map(|(folder, _)| format!("{folder}\\"));
        Self { package: None, folder, group: Some(key.group) }
    }
}

/// A New tag written to its package ([`App::submit_new_tag`]).
#[derive(Debug)]
pub(crate) struct NewTagMade {
    /// `asset.create`'s answer: the package, the tag, its item and, once
    /// open, its `doc`.
    pub reply: Value,
    /// Why it was written but did not open. The package keeps the tag.
    pub unopened: Option<String>,
}

impl NewTagMade {
    /// The tag written to `package` that did not open, for New tag to show
    /// with **Open again** and **Reveal in package**; `None` once it opened.
    pub fn written(&self, package: &str) -> Option<NewTagWritten> {
        let why = self.unopened.clone()?;
        let dir = Path::new(self.reply["dir"].as_str().unwrap_or(""));
        Some(NewTagWritten {
            package: package.to_owned(),
            tag: self.reply["tag"].as_str().unwrap_or("").to_owned(),
            item: format!("item:{package}:{}", self.reply["item"]),
            file: dir.join(self.reply["source"].as_str().unwrap_or("")),
            why,
        })
    }
}

/// A New tag in its package that did not open: where it is and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NewTagWritten {
    pub package: String,
    /// `tag:<group>:<path>`.
    pub tag: String,
    /// `item:<package>:<index>`, the address it opens by.
    pub item: String,
    /// Its source file in the package.
    pub file: PathBuf,
    pub why: String,
}

/// How a written item is brought forward: [`App::go`] outside tests.
type Opener = fn(&mut App, Dest) -> Result<(), String>;

pub(crate) struct NewTagDraft {
    pub scope: NewTagScope,
    pub group: map::FourCC,
    pub path: String,
    pub package: String,
    pub destination: crate::app::new_asset::PackageDraft,
    /// The search of the tag type picker.
    pub query: String,
    /// What was last checked, and why it cannot be created: a refusal of
    /// the inputs, which turns Create off until they change.
    pub checked: Option<(String, Option<String>)>,
    /// Why the last check or write failed (a disk or package error, not
    /// the inputs): they stay as they are and **Retry** checks again.
    pub failure: Option<String>,
    /// The tag Create wrote that did not open.
    pub written: Option<NewTagWritten>,
    /// The path field's caret goes after the prefilled folder the first
    /// time it takes the keyboard, rather than the folder being selected
    /// for the first key to replace.
    pub caret_end: bool,
}

impl NewTagDraft {
    /// A draft for `scope` prefilled from `context`: its type when the
    /// scope offers it, its folder when it lies under the scope's own, and
    /// its package when that is one of `locals` (else the destination
    /// falls back to the edit target).
    pub(crate) fn new(scope: NewTagScope, context: NewTagContext, locals: &[(String, String)]) -> Self {
        let (start, prefix) = scope.start();
        let group = context.group.filter(|g| scope.groups().any(|s| s == *g)).unwrap_or(start);
        let path = context
            .folder
            .filter(|f| f.to_ascii_lowercase().starts_with(prefix))
            .unwrap_or_else(|| prefix.to_owned());
        let package = context.package.filter(|p| locals.iter().any(|(id, _)| id == p)).unwrap_or_default();
        Self {
            scope,
            group,
            path,
            package,
            destination: Default::default(),
            query: String::new(),
            checked: None,
            failure: None,
            written: None,
            caret_end: true,
        }
    }
}

/// Groups whose tag is its imported payload (pixels, samples, a mesh, a
/// skeleton): New tag never writes one blank. Import it, or make it with
/// an asset maker (docs/apps/studio/asset-makers.md).
const PAYLOAD_GROUPS: [&[u8; 4]; 8] = [b"bitm", b"snd!", b"ugh!", b"mode", b"hlmt", b"coll", b"phmo", b"jmad"];
/// Groups a level owns: the scenario and what its build writes.
const LEVEL_GROUPS: [&[u8; 4]; 3] = [b"scnr", b"sbsp", b"ltmp"];

/// Data tags that can start as a schema-backed draft. Structural tags and
/// tags whose primary payload is imported use their own authoring routes.
fn tag_groups() -> impl Iterator<Item = map::FourCC> {
    ::tags::defs::Defs::builtin()
        .groups
        .keys()
        .copied()
        .filter(|group| !PAYLOAD_GROUPS.contains(&&group.0) && !LEVEL_GROUPS.contains(&&group.0))
}

/// Whether New tag can start a tag of `group` (the asset makers' table asks).
pub(crate) fn new_tag_offers(group: map::FourCC) -> bool {
    tag_groups().any(|g| g == group)
}

/// A tag path for New tag's diagnoses to show, of `group`'s kind.
pub(crate) fn example_tag_path(group: map::FourCC) -> String {
    match &group.0 {
        b"wgit" => "ui\\screens\\new_screen".to_owned(),
        b"nhdt" => "ui\\hud\\new_hud".to_owned(),
        _ => format!("my_tags\\new_{}", crate::app::kinds::extension(group)),
    }
}

/// `path` as a tag path of `group` (`\` between folders and the name), or
/// what is wrong with it, named: no name yet, a `..` or `.` part, an empty
/// folder, a leading `\`, or a character a file name cannot hold. A
/// diagnosis with an example gives one of `group`'s kind.
pub(crate) fn new_tag_path(path: &str, group: map::FourCC) -> Result<String, String> {
    let path = path.trim().replace('/', "\\");
    let example = example_tag_path(group);
    if path.is_empty() {
        return Err(format!("Enter a tag path, such as {example}."));
    }
    if path.starts_with('\\') {
        return Err(format!("Use a relative tag path without the leading \\, such as {example}."));
    }
    if path.ends_with('\\') {
        return Err(format!("Enter a name after {path}."));
    }
    for part in path.split('\\') {
        if part == ".." || part == "." {
            return Err(format!("Use a relative tag path without \u{201c}{part}\u{201d}, such as {example}."));
        }
        if part.is_empty() {
            return Err("Remove the empty folder (\\\\) from the path.".to_owned());
        }
        if part.starts_with('.') {
            return Err(format!("\u{201c}{part}\u{201d} starts with a dot, which a folder or name cannot."));
        }
        if part.ends_with(['.', ' ']) {
            return Err(format!("\u{201c}{part}\u{201d} ends with a dot or a space, which a folder or name cannot."));
        }
        if let Some(c) = part.chars().find(|c| [':', '*', '?', '"', '<', '>', '|'].contains(c)) {
            return Err(format!("\u{201c}{part}\u{201d} holds {c}, which a tag path cannot."));
        }
        if part.chars().any(char::is_control) {
            return Err(format!("\u{201c}{part}\u{201d} holds a control character."));
        }
    }
    Ok(path)
}

pub(crate) enum SourceView {
    Tag(String),
    Sound { clip: Clip, peaks: Vec<[i16; 2]> },
    Model(content_kit::mesh::Mesh),
    /// A picture, by its PNG in the package (`app::own_picture`).
    Picture(String),
    VrGrip(Box<super::vr_grip::GripSource>),
    CampaignEvolved { scan: u64, container: String, name: String, metadata: serde_json::Value },
}

pub(crate) struct SourceAsset {
    pub id: String,
    pub package: String,
    pub key: Option<TagKey>,
    pub view: SourceView,
}

impl SourceAsset {
    pub fn asset(&self) -> String {
        self.key.as_ref().map_or_else(|| self.id.clone(), tag_id)
    }

    pub fn title(&self) -> &str {
        match &self.view {
            SourceView::VrGrip(grip) => grip.source_name(),
            SourceView::CampaignEvolved { name, .. } => name.rsplit('/').next().unwrap_or(name),
            SourceView::Picture(_) => self.key.as_ref().map_or("", |key| key.path.rsplit('\\').next().unwrap_or("")),
            _ => self.key.as_ref().map_or("", |key| key.path.as_str()),
        }
    }
}

impl App {
    pub(crate) fn create_in_target(&mut self, request: CreateAsset) {
        // With no package chosen it goes to Unsorted; nothing asks.
        let package = match self.save_package(None) {
            Ok(package) => package,
            Err(why) => return self.error(why),
        };
        if let Err(e) = self.create_asset(request, &package) {
            match e {
                CopyRefusal::Params(m) | CopyRefusal::Refused(m) | CopyRefusal::Failed(m) => {
                    self.error(m)
                }
            }
        }
    }

    pub(crate) fn create_asset(
        &mut self,
        request: CreateAsset,
        package: &str,
    ) -> Result<Value, CopyRefusal> {
        let data = self.data_root();
        let tag = matches!(request, CreateAsset::Tag { .. });
        let mut reply = match request {
            CreateAsset::Copy { asset, to } => {
                let id = AssetId::parse(&asset).map_err(CopyRefusal::Params)?;
                self.asset_copy(&id, package, to.as_deref())?
            }
            CreateAsset::Sound { file, tag, class } => {
                sound_import::import_sound(&data, &file, package, &tag, class.as_deref())?
            }
            CreateAsset::Model { file, tag } => import_model(&data, &file, package, &tag)?,
            CreateAsset::Tag { group, path, maps } => self.new_tag(package, group, &path, maps)?,
        };
        self.refresh_package_document();
        // A new tag opens as any link to it does; a copy or an import from
        // its source, beside the map's tag it may share a key with.
        if tag {
            self.open_written(package, &mut reply, App::go).map_err(CopyRefusal::Failed)?;
            return Ok(reply);
        }
        let id = format!("item:{package}:{}", reply["item"]);
        if !self.open_source_asset(&id, true) {
            return Err(CopyRefusal::Failed(format!(
                "{id} was written but its source could not open"
            )));
        }
        reply["doc"] = json!(id);
        Ok(reply)
    }

    /// The context New tag opens with from the page in front: the tag it
    /// shows (its folder and type) and the package it belongs to, else the
    /// edit target ([`NewTagContext`]).
    pub(crate) fn new_tag_context(&self) -> NewTagContext {
        let front = self.visible_doc().filter(|&doc| doc != Doc::Map);
        let mut context = front
            .and_then(|doc| self.doc_asset(doc))
            .map(|asset| NewTagContext::of_tag(&asset))
            .unwrap_or_default();
        context.package = match front {
            Some(doc @ Doc::SourceAsset(_)) => self.source_asset(doc).map(|s| s.package.clone()),
            Some(Doc::Package) => self.package_document.id().map(str::to_owned),
            _ => None,
        }
        .or_else(|| self.edit_target());
        context
    }

    /// Open New tag: the one flow every entry point opens (the Tags home,
    /// the viewport's More menu and key, New screen tag, New HUD tag,
    /// `shell.dialog {id:"new-tag"}`), prefilled from `context`.
    pub(crate) fn open_new_tag(&mut self, scope: NewTagScope, context: NewTagContext) {
        let locals = self.local_packages();
        self.edits.new_tag = Some(NewTagDraft::new(scope, context, &locals));
    }

    /// Close New tag, writing nothing.
    pub(crate) fn cancel_new_tag(&mut self) {
        self.edits.new_tag = None;
    }

    /// Why a New tag in `scope` cannot be written to `package` at `path`,
    /// writing nothing: no package chosen, a type the scope does not offer,
    /// then [`Self::new_tag_check`]'s path, open maps, repository and
    /// package. The tag's key when it can.
    pub(crate) fn new_tag_ready(
        &mut self,
        scope: &NewTagScope,
        package: &str,
        group: map::FourCC,
        path: &str,
    ) -> Result<TagKey, CopyRefusal> {
        if package.trim().is_empty() {
            return Err(CopyRefusal::Params("Choose or create a local package".into()));
        }
        if tag_groups().any(|g| g == group) && !scope.groups().any(|g| g == group) {
            return Err(CopyRefusal::Refused(format!(
                "{} is not a tag type of {}",
                fourcc_text(group),
                scope.label()
            )));
        }
        self.new_tag_check(Some(package), group, path)
    }

    /// New tag's **Create tag**: check it again ([`Self::new_tag_ready`]:
    /// another editor may have got there first), write the tag's defaults
    /// into `package`, then open the item through [`App::go`]. A refusal
    /// writes nothing. A tag that is written and then does not open stays
    /// in the package; [`NewTagMade::unopened`] and the log say why.
    pub(crate) fn submit_new_tag(
        &mut self,
        scope: &NewTagScope,
        package: &str,
        group: map::FourCC,
        path: &str,
    ) -> Result<NewTagMade, CopyRefusal> {
        self.submit_new_tag_with(scope, package, group, path, App::go)
    }

    pub(crate) fn submit_new_tag_with(
        &mut self,
        scope: &NewTagScope,
        package: &str,
        group: map::FourCC,
        path: &str,
        open: Opener,
    ) -> Result<NewTagMade, CopyRefusal> {
        let key = self.new_tag_ready(scope, package, group, path)?;
        let mut reply = self.new_tag(package, group, &key.path, scope.maps())?;
        self.refresh_package_document();
        let unopened = self.open_written(package, &mut reply, open).err();
        if let Some(why) = &unopened {
            self.error(why.clone());
        }
        Ok(NewTagMade { reply, unopened })
    }

    /// New tag's **Open again** for a tag it wrote that did not open.
    pub(crate) fn new_tag_open_again(&mut self, written: &NewTagWritten) -> Result<(), String> {
        self.go(Dest::Key(written.item.clone()))
            .map_err(|why| format!("{} is in {} but did not open: {why}", written.tag, written.package))
    }

    /// New tag's **Reveal in package**: the written tag's source file.
    pub(crate) fn new_tag_reveal(&mut self, written: &NewTagWritten) {
        self.reveal_path(&written.file.display().to_string());
    }

    /// Bring the item `reply` names forward through `open`, and name its
    /// `doc` in the reply.
    fn open_written(&mut self, package: &str, reply: &mut Value, open: Opener) -> Result<(), String> {
        let id = format!("item:{package}:{}", reply["item"]);
        open(self, Dest::Key(id.clone()))
            .map_err(|why| format!("{id} was written to {package} but did not open: {why}"))?;
        reply["doc"] = json!(id);
        Ok(())
    }

    fn new_tag(
        &mut self,
        package: &str,
        group: map::FourCC,
        path: &str,
        maps: Maps,
    ) -> Result<Value, CopyRefusal> {
        let key = self.new_tag_check(Some(package), group, path)?;
        let dir = sound_import::package_dir(&self.data_root(), package)?;
        // A camera track starts from the default unit track's points,
        // flipped so the pitch rises (docs/apps/studio/camera-tracks.md).
        let (yaml, unseeded) = if group == super::camera_track::TRAK {
            super::camera_track::new_tag_text(self)
        } else {
            (b"fields: {}\n".to_vec(), None)
        };
        let mut reply = write_tag_item(&dir, package, &key, maps, &yaml, true)?;
        if let Some(why) = unseeded {
            self.info(format!("New camera track {}: it starts empty ({why})", key.path));
            reply["unseeded"] = json!(why);
        }
        Ok(reply)
    }

    /// Why a new tag cannot be created, writing nothing: the type, the path,
    /// an open map or the tag repository holding it and, once a package is
    /// chosen, the package holding it.
    pub(crate) fn new_tag_check(
        &mut self,
        package: Option<&str>,
        group: map::FourCC,
        path: &str,
    ) -> Result<TagKey, CopyRefusal> {
        use CopyRefusal::{Params, Refused};
        if PAYLOAD_GROUPS.contains(&&group.0) {
            return Err(Refused(format!(
                "a {} tag is its imported payload: import it or make it with an asset maker, as New tag writes none blank",
                fourcc_text(group)
            )));
        }
        if !tag_groups().any(|g| g == group) {
            return Err(Refused(format!("{} has no starter tag source", fourcc_text(group))));
        }
        let key = TagKey::new(group, new_tag_path(path, group).map_err(Params)?);
        self.sync_tags();
        let in_map = self.tags.tags().iter().any(|tag| {
            tag.group == key.group && tag.name.eq_ignore_ascii_case(&key.path)
        });
        let in_hud_map = self.hud.session.as_ref().is_some_and(|session| {
            session.tags_of(key.group).iter().any(|(_, path)| path.eq_ignore_ascii_case(&key.path))
        });
        if in_map || in_hud_map {
            return Err(Refused(format!("{} already exists in an open map", tag_id(&key))));
        }
        let root = self.tags_root();
        if TagRepo::open(&root).is_ok_and(|repo| repo.path_of(&key, None).exists()) {
            return Err(Refused(format!("{} already exists in the tag repository", tag_id(&key))));
        }
        if let Some(package) = package {
            let source = format!("tags/{}.{}.yaml", key.path.replace('\\', "/"), fourcc_text(key.group));
            crate::app::new_asset::package_room(&self.data_root(), package, &key, &source)?;
        }
        Ok(key)
    }

    pub(crate) fn source_asset(&self, doc: Doc) -> Option<&SourceAsset> {
        let Doc::SourceAsset(index) = doc else {
            return None;
        };
        self.source_assets.get(index)?.as_ref()
    }

    pub(crate) fn open_source_asset(&mut self, asset: &str, authored: bool) -> bool {
        let Ok(id) = AssetId::parse(asset) else {
            return false;
        };
        let (package, index) = match id {
            AssetId::Item(package, index) => (package, index),
            AssetId::Tag(key) => {
                let name = format!("{}:{}", fourcc_text(key.group), key.path);
                if tag_api::find_tag(&self.tags, &name).is_some() {
                    return false;
                }
                let set = read_set(&self.data_root());
                let Some(found) = set.on.iter().find_map(|entry| {
                    let loaded = &entry.loaded;
                    let index = loaded.package.manifest.items.iter().position(|item| {
                        added_tag(item).as_ref() == Some(&key)
                            && matches!(
                                item.kind,
                                ItemKind::Tag | ItemKind::Sound | ItemKind::Model | ItemKind::Bitmap
                            )
                    })?;
                    Some((loaded.package.name().to_owned(), index))
                }) else {
                    return false;
                };
                found
            }
            _ => return false,
        };
        let Some(source) = source_asset(&self.data_root(), &package, index) else {
            return false;
        };
        let key = source.key.as_ref().expect("authored tag source");
        let name = format!("{}:{}", fourcc_text(key.group), key.path);
        if !authored && tag_api::find_tag(&self.tags, &name).is_some() {
            return false;
        }
        let index = match self
            .source_assets
            .iter()
            .position(|s| s.as_ref().is_some_and(|s| s.id == source.id))
        {
            Some(index) => {
                self.source_assets[index] = Some(source);
                index
            }
            None => {
                self.source_assets.push(Some(source));
                self.source_assets.len() - 1
            }
        };
        self.open_doc(Doc::SourceAsset(index));
        true
    }
}

pub(crate) fn source_asset(data: &Path, package: &str, index: usize) -> Option<SourceAsset> {
    let dir = sound_import::package_dir(data, package).ok()?;
    let loaded = Loaded::from_dir(&dir).ok()?;
    let item = loaded.package.manifest.items.get(index)?;
    let key = added_tag(item)?;
    let bytes = loaded.files.get(item.source.as_ref()?)?;
    let view = match item.kind {
        ItemKind::Tag => SourceView::Tag(std::str::from_utf8(bytes).ok()?.to_owned()),
        ItemKind::Sound => {
            let clip = ::workspace::import::read_wav(bytes).ok()?;
            let clip = Clip {
                rate: clip.rate,
                channels: clip.channels,
                pcm: clip.pcm.into(),
            };
            let peaks = clip.peaks(512);
            SourceView::Sound { clip, peaks }
        }
        ItemKind::Model => {
            let source = content_kit::source::parse(std::str::from_utf8(bytes).ok()?).ok()?;
            SourceView::Model(content_kit::mesh::build(&source).ok()?)
        }
        ItemKind::Bitmap => {
            ::workspace::decode_png(bytes).ok()?;
            SourceView::Picture(item.source.clone()?)
        }
        _ => return None,
    };
    Some(SourceAsset {
        id: format!("item:{package}:{index}"),
        package: package.into(),
        key: Some(key),
        view,
    })
}

fn import_model(data: &Path, file: &Path, package: &str, tag: &str) -> Result<Value, CopyRefusal> {
    use CopyRefusal::{Failed, Params, Refused};
    let tag = tag.trim().replace('/', "\\");
    if tag
        .split('\\')
        .any(|part| part.is_empty() || part.contains(['.', ':', '\0']))
    {
        return Err(Params(
            "the tag must be a path such as models\\invented\\model".into(),
        ));
    }
    let read = |path: &Path| fs::read(path).map_err(|e| Failed(format!("{}: {e}", path.display())));
    let yaml = read(file)?;
    let source =
        content_kit::source::parse(std::str::from_utf8(&yaml).map_err(|e| Refused(e.to_string()))?)
            .map_err(|e| Refused(format!("{e:#}")))?;
    if source.atlas.is_empty() || source.atlas.contains(['/', '\\']) || source.atlas.contains("..")
    {
        return Err(Refused(
            "the atlas must name a PNG beside the model source".into(),
        ));
    }
    let dir = sound_import::package_dir(data, package)?;
    let png_name = format!("{}.png", source.atlas);
    let png = read(&file.with_file_name(&png_name))?;
    let mut loaded = Loaded::from_dir(&dir).map_err(|e| Failed(e.to_string()))?;
    let mut manifest = loaded.package.manifest;
    let folder = format!("models/{}", tag.replace('\\', "/"));
    let model = format!("{folder}/model.yaml");
    let atlas = format!("{folder}/{png_name}");
    let make_item = |kind, source, tag| Item {
        kind,
        source: Some(source),
        tag,
        inputs: Vec::new(),
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let item = make_item(ItemKind::Model, model.clone(), Some(tag.clone()));
    if manifest
        .items
        .iter()
        .any(|i| added_tag(i) == added_tag(&item))
    {
        return Err(Refused(format!(
            "package {package:?} adds hlmt:{tag} already"
        )));
    }
    let index = manifest.items.len();
    let files = [(model.clone(), yaml), (atlas.clone(), png)];
    for (path, bytes) in &files {
        loaded.files.insert(path.clone(), bytes.clone());
    }
    let builder = ::workspace::builder(ItemKind::Model).expect("registered model builder");
    (builder.check)(&::workspace::Job {
        item: &item,
        source: &loaded.files[&model],
        files: &loaded.files,
    })
    .map_err(|e| Refused(e.why))?;
    manifest.items.push(item);
    manifest.items.push(make_item(ItemKind::Data, atlas, None));
    manifest.validate().map_err(|e| Refused(e.to_string()))?;

    let manifest_path = dir.join(MANIFEST_FILE);
    let before = read(&manifest_path)?;
    let lock_path = dir.join(LOCK_FILE);
    let old_lock = lock_path.exists().then(|| read(&lock_path)).transpose()?;
    let mut written = Vec::new();
    let mut manifest_touched = false;
    let mut lock_touched = false;
    let write = || -> std::io::Result<()> {
        fs::create_dir_all(dir.join(folder))?;
        for (path, bytes) in &files {
            let path = dir.join(path);
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?;
            written.push(path);
            file.write_all(bytes)?;
        }
        manifest_touched = true;
        fs::write(&manifest_path, manifest.to_toml())?;
        let updated = Loaded::from_dir(&dir).map_err(std::io::Error::other)?;
        lock_touched = true;
        fs::write(&lock_path, updated.package.lock.to_toml())
    };
    if let Err(e) = (write)() {
        if manifest_touched {
            let _ = fs::write(manifest_path, before);
        }
        if lock_touched {
            if let Some(lock) = old_lock {
                let _ = fs::write(lock_path, lock);
            } else {
                let _ = fs::remove_file(lock_path);
            }
        }
        for path in written {
            let _ = fs::remove_file(path);
        }
        return Err(Failed(format!("writing model to {package}: {e}")));
    }
    Ok(
        json!({"package": package, "tag": format!("tag:hlmt:{tag}"), "source": model, "item": index, "dir": dir}),
    )
}
