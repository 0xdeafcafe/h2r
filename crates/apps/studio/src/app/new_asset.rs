//! New picture (docs/apps/studio/new-asset.md): one entry for making a
//! picture. Pick what it is (texture, icon, decal, sprite), say what
//! it shows, and the image source in use (Codex by default) makes it at the
//! kind's size; the picture is previewed, then **Keep** puts it into a
//! local package as a `bitmap` item (`import.bitmap`'s rules) with the
//! prompt, the generator and the cards cited beside it.
//!
//! The window (`ui::new_asset`), `asset.kinds`, `asset.new`,
//! `asset.new.result`, `asset.new.keep`, `asset.new.open` and
//! `asset.new.close` (`api::new_asset`) all call
//! what is here. The picture is an ordinary image job
//! (`app::image_gen`), made to a size with no slot; nothing of the disc is
//! sent (no references), and a brief steers it as it does `image.generate`.
//! Keep is the owner's verdict (`scope::OWNER_ONLY`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ::tags::repo::TagKey;
use ::workspace::importer::{clean_tag, file_stem};
use content::package::{MANIFEST_FILE, Manifest};
use serde_json::{Value, json};

use super::App;
use super::assets::CopyRefusal;
use super::bitmap_import::import_bitmap;
use super::image_gen::GenInput;
use crate::codex_link::{LinkError, STALE};
use crate::imagegen::Alpha;

/// One thing the window can make.
pub struct AssetKind {
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// The size the picture is made at, in pixels.
    pub size: (u32, u32),
    /// Opaque, or with a transparent background.
    pub alpha: Alpha,
    /// The folder of the tag the picture takes in a package.
    pub folder: &'static str,
    /// What the generator is told before the user's words.
    pub preface: &'static str,
}

pub const KINDS: &[AssetKind] = &[
    AssetKind {
        id: "texture",
        label: "Texture",
        about: "A surface that tiles: floors, walls, metal, rock",
        size: (512, 512),
        alpha: Alpha::Opaque,
        folder: "textures",
        preface: "A seamless, tileable game texture, square, evenly lit from the front with no baked shadows, no text, no border, filling the whole picture.",
    },
    AssetKind {
        id: "icon",
        label: "Icon",
        about: "A bold symbol for a menu or the HUD, on a clear background",
        size: (256, 256),
        alpha: Alpha::Auto,
        folder: "ui\\icons",
        preface: "A flat, bold, high-contrast game interface icon, centred on a transparent background, with no text.",
    },
    AssetKind {
        id: "decal",
        label: "Decal",
        about: "A mark laid on a surface: scorch, stencil, graffiti, grime",
        size: (512, 512),
        alpha: Alpha::Auto,
        folder: "decals",
        preface: "A decal to lay on a surface, centred on a transparent background, soft edges where it should fade, no text unless asked.",
    },
    AssetKind {
        id: "sprite",
        label: "Sprite",
        about: "A picture for effects and particles: smoke, spark, glow",
        size: (256, 256),
        alpha: Alpha::Auto,
        folder: "effects\\sprites",
        preface: "A game effect sprite, centred on a transparent background, fading out toward the edges, no text.",
    },
];

/// Kinds named in the docs and the API's refusals, not made here: Codex
/// makes pictures, and a model needs a mesh.
pub const NOT_MADE: &[(&str, &str)] = &[(
    "model",
    "Codex makes pictures, not meshes: make the model's skin here as a texture, and build the mesh with Studio's Modeling tool (import.model)",
)];

pub fn kind(id: &str) -> Option<&'static AssetKind> {
    KINDS.iter().find(|k| k.id == id)
}

/// The ids, `texture, icon, decal or sprite`.
pub fn kind_ids() -> String {
    let ids: Vec<&str> = KINDS.iter().map(|k| k.id).collect();
    match ids.split_last() {
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
        None => String::new(),
    }
}

/// What is asked of [`App::new_asset_start`].
pub struct NewRequest {
    pub source: Option<String>,
    pub kind: String,
    /// The user's words.
    pub prompt: String,
    /// The name of the item (letters, digits, `_`); made from the prompt
    /// when empty.
    pub name: Option<String>,
    pub package: Option<String>,
    /// Another size than the kind's.
    pub size: Option<(u32, u32)>,
    /// A reference brief's text and stamp.
    pub brief: Option<(String, reference_kit::brief::Stamp)>,
}

/// Why an asset was not started.
#[derive(Debug)]
pub enum NewError {
    /// A parameter is wrong.
    Params(String),
    /// Codex is missing or signed out: carries the fix.
    Codex(LinkError),
    /// Anything else the app refused.
    Refused(String),
}

impl std::fmt::Display for NewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NewError::Params(m) | NewError::Refused(m) => f.write_str(m),
            NewError::Codex(e) => write!(f, "{}", e.message),
        }
    }
}

/// An asset being made or made.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The image job that makes it (the asset's id).
    pub job: u64,
    pub kind: &'static str,
    pub name: String,
    /// The tag it takes in the package, `folder\name`.
    pub tag: String,
    pub package: Option<String>,
    /// The user's words.
    pub prompt: String,
    pub cite: Option<String>,
    /// Where it was kept, once it was.
    pub kept: Option<Value>,
    /// When it was asked, ms since the epoch.
    pub started_ms: u64,
}

/// What a made file becomes in a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Made {
    Bitmap,
    Sound,
}

/// Where Keep writes in a local package.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    /// `bitm textures\rust`.
    pub tag: String,
    /// The source file in the package, `bitmaps/rust.png`.
    pub file: String,
    /// The package's directory.
    pub dir: PathBuf,
}

/// The directory of local package `package` when it can take a new item for
/// `key` with its source at `file`. Refused when the package adds the tag
/// already or the file is there (two tags with one last name share a file).
pub(crate) fn package_room(data_root: &Path, package: &str, key: &TagKey, file: &str) -> Result<PathBuf, CopyRefusal> {
    use CopyRefusal::{Failed, Refused};
    let dir = super::sound_import::package_dir(data_root, package)?;
    let path = dir.join(MANIFEST_FILE);
    let fail = |e: String| Failed(format!("{}: {e}", path.display()));
    let text = std::fs::read_to_string(&path).map_err(|e| fail(e.to_string()))?;
    let manifest = Manifest::from_toml(&text).map_err(|e| fail(e.to_string()))?;
    if manifest.items.iter().any(|i| ::workspace::added_tag(i).as_ref() == Some(key)) {
        return Err(Refused(format!("package {package:?} adds {}:{} already", key.group, key.path)));
    }
    if dir.join(file).exists() {
        return Err(Refused(format!("{} exists", dir.join(file).display())));
    }
    Ok(dir)
}

/// Checks `tag` against local package `package` as Keep will, writing
/// nothing: the tag path, the package and [`package_room`].
pub fn check_target(data_root: &Path, package: &str, made: Made, tag: &str) -> Result<Target, String> {
    let tag = clean_tag(tag).map_err(|e| keep_words(&super::sound_import::refusal(e)))?;
    let (group, folder, ext) = match made {
        Made::Bitmap => (*b"bitm", "bitmap", "png"),
        Made::Sound => (*b"snd!", "sound", "wav"),
    };
    let key = TagKey::new(map::FourCC(group), tag.clone());
    let file = format!("{folder}s/{}.{ext}", file_stem(&tag, folder));
    let dir = package_room(data_root, package, &key, &file).map_err(|e| keep_words(&e))?;
    Ok(Target { tag: format!("{} {tag}", key.group), file, dir })
}

/// How long a [`check_target`] answer is shown before the disk is read again.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// [`check_target`] for a window that asks every frame: the last answer
/// until the question changes or it is old.
#[derive(Default)]
pub struct TargetCheck {
    asked: Option<(Instant, String, Made, String)>,
    answer: Option<Result<Target, String>>,
}

impl TargetCheck {
    pub fn get(&mut self, data_root: &Path, package: &str, made: Made, tag: &str) -> Result<Target, String> {
        let same = self.asked.as_ref().is_some_and(|(at, p, m, t)| {
            at.elapsed() < CHECK_EVERY && p == package && *m == made && t == tag
        });
        if !same {
            self.asked = Some((Instant::now(), package.to_owned(), made, tag.to_owned()));
            self.answer = None;
        }
        self.answer.get_or_insert_with(|| check_target(data_root, package, made, tag)).clone()
    }

    /// Ask again next time: something was written.
    pub fn clear(&mut self) {
        self.asked = None;
        self.answer = None;
    }
}

/// `made` (`folder\name`) under the name in the window's name field, when
/// that holds one.
pub fn keep_tag(made: &str, name: &str) -> Result<String, String> {
    if name.trim().is_empty() {
        return Ok(made.to_owned());
    }
    let name = clean_name(name)?;
    Ok(match made.rsplit_once('\\') {
        Some((folder, _)) => format!("{folder}\\{name}"),
        None => name,
    })
}

/// The package chooser belongs to one draft. Its selected id stays in the
/// form so opening a picture through the API and drawing it agree.
#[derive(Default)]
pub(crate) struct PackageDraft {
    pub choosing: bool,
    pub creating: bool,
    pub query: String,
    pub name: String,
    pub error: Option<String>,
    pub missing: Option<String>,
}

/// The window's fields.
#[derive(Clone, Debug, Default)]
pub struct Form {
    pub source: Option<String>,
    pub settings: bool,
    pub open: bool,
    pub kind: usize,
    pub prompt: String,
    pub name: String,
    pub package: String,
    pub line: String,
    /// The size against the kind's own: -1 small (half), 0 normal, 1 large (double).
    pub scale: i8,
    /// The art brief the picture is steered by (a `reference.brief` sha256).
    pub brief: Option<String>,
}

/// The size choices the window offers, by [`Form::scale`] + 1.
pub const SCALES: [&str; 3] = ["Small", "Normal", "Large"];

/// `kind`'s size made smaller (-1), as is (0) or larger (1): half or double,
/// each side kept between 64 and 2048 pixels.
pub fn scaled(size: (u32, u32), scale: i8) -> (u32, u32) {
    let by = |n: u32| match scale {
        s if s < 0 => n / 2,
        s if s > 0 => n * 2,
        _ => n,
    };
    (by(size.0).clamp(64, 2048), by(size.1).clamp(64, 2048))
}

/// A refusal of Keep in words.
pub fn keep_words(e: &CopyRefusal) -> String {
    match e {
        CopyRefusal::Params(m) | CopyRefusal::Refused(m) => m.clone(),
        CopyRefusal::Failed(m) => format!("A file did not write: {m}"),
    }
}

/// The New asset window and the assets it made.
#[derive(Default)]
pub struct NewAsset {
    pub form: Form,
    pub made: Vec<Pending>,
    /// What the New picture dialog's last Codex action said (or why it failed).
    pub codex_note: Option<Result<String, String>>,
}

impl NewAsset {
    /// The asset of job `id`, else the newest.
    pub fn find(&self, id: Option<u64>) -> Option<&Pending> {
        match id {
            Some(id) => self.made.iter().find(|p| p.job == id),
            None => self.made.last(),
        }
    }
}

/// An item name from words: lowercase letters and digits joined by `_`, at
/// most 32 characters, the first few words.
pub fn name_from(words: &str) -> String {
    let mut out = String::new();
    for w in words
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(4)
    {
        if !out.is_empty() {
            out.push('_');
        }
        out.push_str(&w.to_ascii_lowercase());
    }
    out.truncate(32);
    let out = out.trim_end_matches('_').to_owned();
    if out.is_empty() { "asset".to_owned() } else { out }
}

/// A name checked for a tag: letters, digits, `_` and `-`.
fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n.len() > 48 || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("name {n:?}: letters, digits, _ and - only, at most 48"));
    }
    Ok(n.to_owned())
}

/// What to do about a picture the source could not make.
pub fn fix_for(error: &str) -> Option<&'static str> {
    match error {
        "missing" => Some("Install the Codex CLI (`npm install -g @openai/codex` or `brew install codex`), then choose Content > New picture > Codex > Sign in."),
        "unauthenticated" => Some("Choose Content > New picture > Codex > Sign in (it opens your browser), or run `codex login` and sign in with ChatGPT."),
        "quota" => Some("The ChatGPT allowance is used up: try again after it resets, or sign in to another account (Content > New picture > Codex > Sign out, then Sign in)."),
        "no_image" => Some("Codex answered without a picture: try again, or say more plainly what the picture shows."),
        _ => None,
    }
}

impl App {
    /// Points the Codex link at Studio's settings file in the data root
    /// (the saved model), once per data root.
    pub fn codex_settings(&self) {
        self.codex.use_settings(self.data_root().join("studio").join("codex.json"));
    }

    /// Starts the asset's picture. The answer is [`App::new_asset_report`]'s
    /// first read, so a caller has the tag and the size at once.
    pub fn new_asset_start(&mut self, req: NewRequest) -> Result<Value, NewError> {
        self.codex_settings();
        let kind = kind(&req.kind)
            .ok_or_else(|| NewError::Params(format!("kind {:?}: {}", req.kind, kind_ids())))?;
        if req.prompt.trim().is_empty() {
            return Err(NewError::Params("prompt is empty: say what the picture shows".into()));
        }
        let size = req.size.unwrap_or(kind.size);
        if size.0 == 0 || size.1 == 0 || size.0 > 4096 || size.1 > 4096 {
            return Err(NewError::Params("size is [w, h], each 1 to 4096".into()));
        }
        let name = match req.name.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            Some(n) => clean_name(n).map_err(NewError::Params)?,
            None => name_from(&req.prompt),
        };
        // Codex has to be there and signed in: say so before a job that
        // would only fail, with the fix.
        let source: Option<std::sync::Arc<dyn crate::imagegen::ImageSource>> = match req.source.as_deref() {
            None => None,
            Some(id) if id == self.imagegen.source_name() => None,
            Some("claude") => Some(std::sync::Arc::new(crate::imagegen::claude::ClaudeCli::default())),
            Some("codex") => Some(std::sync::Arc::new(crate::codex_link::Linked(self.codex.clone()))),
            Some(id) => return Err(NewError::Params(format!("unknown picture source {id:?}, choose codex or claude"))),
        };
        if source.as_ref().map_or(self.imagegen.source_name(), |s| s.name()) == "codex" {
            let st = self.codex.status(Some(STALE));
            if let Some(e) = LinkError::from_status(&st) {
                return Err(NewError::Codex(e));
            }
        }
        let mut words = kind.preface.to_owned();
        if let Some((text, _)) = &req.brief
            && !text.is_empty()
        {
            words = format!("{text}\n\n{words}");
        }
        words = format!("{words}\n\nThe picture: {}", req.prompt.trim());
        let cite = req.brief.as_ref().map(|(_, stamp)| format!("brief {} (index {})", stamp.sha256, stamp.index_revision));
        let input = GenInput {
            prompt: words,
            references: Vec::new(),
            slot: None,
            size: Some(size),
            alpha: kind.alpha,
            out: None,
            from: None,
        };
        let id = self.start_image(input, None, false, req.brief.map(|(_, stamp)| stamp), source)
            .map_err(NewError::Refused)?;
        let package = req
            .package
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .or_else(|| super::package_doc::target(&self.data_root()));
        self.new_asset.made.push(Pending {
            job: id,
            kind: kind.id,
            name: name.clone(),
            tag: format!("{}\\{name}", kind.folder),
            package,
            prompt: req.prompt.trim().to_owned(),
            cite,
            kept: None,
            started_ms: super::films::now_ms(),
        });
        while self.new_asset.made.len() > 16 {
            self.new_asset.made.remove(0);
        }
        self.new_asset_report(Some(id)).map_err(NewError::Refused)
    }

    /// The asset of job `id` (the newest without): its state, its picture
    /// once made, why it failed with the fix, and where it was kept.
    pub fn new_asset_report(&mut self, id: Option<u64>) -> Result<Value, String> {
        self.imagegen.poll();
        let made = self
            .new_asset
            .find(id)
            .cloned()
            .ok_or_else(|| match id {
                Some(id) => format!("no asset {id} (asset.new starts one)"),
                None => "no asset yet: asset.new starts one".to_owned(),
            })?;
        let job = self
            .imagegen
            .job(made.job)
            .ok_or_else(|| format!("the picture of asset {} is gone", made.job))?;
        let mut v = json!({
            "id": made.job,
            "state": job.state_name(),
            "kind": made.kind,
            "name": made.name,
            "tag": made.tag,
            "package": made.package,
            "prompt": made.prompt,
            "cite": made.cite,
            "source": job.generator,
            "kept": made.kept,
        });
        if let Some(o) = job.outcome() {
            v["path"] = json!(o.fitted.display().to_string());
            v["size"] = json!([o.fitted_size.0, o.fitted_size.1]);
            v["generator"] = json!(o.generator);
        }
        if job.outcome().is_none() && job.error().is_none() {
            v["seconds"] = json!(super::films::now_ms().saturating_sub(made.started_ms) / 1000);
        }
        if let Some(e) = job.error() {
            v["error"] = json!(e.kind());
            v["why"] = json!(e.message());
            let fix = match (job.generator, e.kind()) {
                ("codex", error) => fix_for(error),
                ("claude", "missing") => Some("Install Claude Code, then run `claude auth login`."),
                ("claude", "unauthenticated") => Some("Run `claude auth login` and try again."),
                (_, "quota") => Some("Try again when the allowance resets or choose another generator."),
                (_, "no_image") => Some("Simplify the picture description and try again."),
                _ => None,
            };
            v["fix"] = json!(fix);
        }
        Ok(v)
    }

    /// The art briefs a picture can be steered by: sha256 and one line each
    /// (the cards in it and the start of its digest), newest first.
    pub fn new_asset_briefs(&self) -> Vec<(String, String)> {
        crate::api::reference::picture_briefs(self)
            .into_iter()
            .map(|b| {
                let cards = if b.cards.is_empty() { "no cards".to_owned() } else { b.cards.join(", ") };
                let label = format!("{} \u{b7} {}", cards, &b.sha256[..b.sha256.len().min(8)]);
                (b.sha256, label)
            })
            .collect()
    }

    /// The brief `sha256` names, as the picture takes it: its words and its stamp.
    pub fn new_asset_brief(&self, sha256: &str) -> Result<(String, reference_kit::brief::Stamp), String> {
        crate::api::reference::find_brief(self, sha256)
            .map(|b| (b.text.clone(), b.stamp()))
            .map_err(|e| format!("The art brief is gone: {}", e.message))
    }

    /// The package asset `id` (the newest without) was asked to go in.
    pub fn new_asset_package(&self, id: Option<u64>) -> Option<String> {
        self.new_asset.find(id).and_then(|m| m.package.clone())
    }

    /// The local packages a picture can be kept in, by id.
    pub fn new_asset_packages(&self) -> Vec<String> {
        let listed = super::package_doc::list(&self.data_root());
        listed["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["editable"] == true)
            .filter_map(|p| p["id"].as_str().map(str::to_owned))
            .collect()
    }

    /// The owner's Keep: the made picture into the local package `package`
    /// as a `bitmap` item for `tag` (the asset's own, `folder\name`,
    /// without), with `<name>.provenance.json` beside its source.
    pub fn new_asset_keep(&mut self, id: Option<u64>, package: &str, tag: Option<&str>) -> Result<Value, CopyRefusal> {
        self.imagegen.poll();
        let made = self
            .new_asset
            .find(id)
            .cloned()
            .ok_or_else(|| CopyRefusal::Params("no asset to keep: asset.new starts one".into()))?;
        let (fitted, generator, sent, revised) = {
            let job = self
                .imagegen
                .job(made.job)
                .ok_or_else(|| CopyRefusal::Refused(format!("the picture of asset {} is gone", made.job)))?;
            let o = job.outcome().ok_or_else(|| {
                CopyRefusal::Refused(format!("asset {} has no picture yet ({})", made.job, job.state_name()))
            })?;
            (o.fitted.clone(), o.generator.clone(), o.sent_prompt.clone(), o.revised_prompt.clone())
        };
        let tag = tag.map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&made.tag).to_owned();
        let mut out = import_bitmap(&self.data_root(), &fitted, package, &tag)?;
        let record = json!({
            "kind": "h2recomp made asset",
            "note": "Original AI-made art. No picture of the game was sent to the generator.",
            "asset": made.kind,
            "tag": tag,
            "cite": made.cite,
            "generator": generator,
            "prompt": made.prompt,
            "sent_prompt": sent,
            "revised_prompt": revised,
            "stored": "the build writes one linear ARGB8888 image with no mips (workspace::bitmap)",
        });
        out["provenance"] = json!(sidecar(&out, "provenance.json", record.to_string().as_bytes()));
        out["cite"] = json!(made.cite);
        if let Some(p) = self.new_asset.made.iter_mut().find(|p| p.job == made.job) {
            p.kept = Some(json!({"package": package, "tag": tag}));
        }
        Ok(out)
    }
}

impl App {
    /// The Codex link as `codex.status` answers it, the status read again
    /// when `refresh` or stale.
    pub fn codex_status_json(&mut self, refresh: bool) -> Value {
        self.codex_settings();
        let st = self.codex.status(if refresh { None } else { Some(STALE) });
        self.codex_json(&st)
    }

    /// `st` with the link's model, the image source in use and the Test
    /// button's picture.
    pub fn codex_json(&mut self, st: &crate::codex_link::Status) -> Value {
        let mut v = self.codex.json(st);
        v["image_source"] = json!(self.imagegen.source_name());
        v["test"] = self.codex_test_json();
        v
    }

    /// The Test button's picture: `null` before a test, else its state.
    pub fn codex_test_json(&mut self) -> Value {
        self.imagegen.poll();
        let Some(id) = self.codex.test_job() else {
            return Value::Null;
        };
        let Some(job) = self.imagegen.job(id) else {
            return Value::Null;
        };
        let mut v = json!({"id": id, "state": job.state_name()});
        if let Some(o) = job.outcome() {
            v["path"] = json!(o.fitted.display().to_string());
            v["generator"] = json!(o.generator);
        }
        if let Some(e) = job.error() {
            v["error"] = json!(e.kind());
            v["why"] = json!(e.message());
            v["fix"] = json!(fix_for(e.kind()));
        }
        v
    }

    /// The Test button: one tiny picture through the image source in use,
    /// to see that Codex is installed, signed in and can draw. The job's
    /// id; `codex.status` reports it.
    pub fn codex_test(&mut self) -> Result<u64, NewError> {
        self.codex_settings();
        if self.imagegen.source_name() == "codex" {
            let st = self.codex.status(None);
            if let Some(e) = LinkError::from_status(&st) {
                return Err(NewError::Codex(e));
            }
        }
        let input = GenInput {
            prompt: "A small flat white circle centred on a plain blue background. Nothing else.".to_owned(),
            references: Vec::new(),
            slot: None,
            size: Some((64, 64)),
            alpha: Alpha::Opaque,
            out: None,
            from: None,
        };
        let id = self.image_generate(input).map_err(NewError::Refused)?;
        self.codex.set_test_job(Some(id));
        Ok(id)
    }
}

/// `<imported source's stem>.<suffix>` beside the imported source.
fn sidecar(imported: &Value, suffix: &str, bytes: &[u8]) -> Option<String> {
    let dir = std::path::Path::new(imported["dir"].as_str()?);
    let source = std::path::Path::new(imported["source"].as_str()?);
    let source: PathBuf = if source.is_absolute() { source.to_owned() } else { dir.join(source) };
    let stem = source.file_stem()?.to_str()?;
    let path = source.with_file_name(format!("{stem}.{suffix}"));
    std::fs::write(&path, bytes).ok()?;
    Some(path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_made_from_the_first_words() {
        assert_eq!(name_from("A rusty Metal floor, with bolts!"), "a_rusty_metal_floor");
        assert_eq!(name_from("!!!"), "asset");
        assert_eq!(name_from(""), "asset");
    }

    #[test]
    fn sizes_halve_and_double_inside_their_bounds() {
        assert_eq!(scaled((512, 512), -1), (256, 256));
        assert_eq!(scaled((512, 512), 0), (512, 512));
        assert_eq!(scaled((512, 512), 1), (1024, 1024));
        assert_eq!(scaled((100, 100), -1), (64, 64));
        assert_eq!(scaled((2000, 2000), 1), (2048, 2048));
    }

    #[test]
    fn a_keep_refusal_is_said_in_words() {
        assert_eq!(keep_words(&CopyRefusal::Refused("no package".into())), "no package");
        assert!(keep_words(&CopyRefusal::Failed("disk full".into())).starts_with("A file did not write"));
    }

    #[test]
    fn a_name_is_checked() {
        assert!(clean_name("my-icon_2").is_ok());
        assert!(clean_name("my icon").is_err());
        assert!(clean_name("").is_err());
    }

    #[test]
    fn keep_takes_the_name_field_over_the_made_name() {
        assert_eq!(keep_tag(r"ui\icons\badge", "").unwrap(), r"ui\icons\badge");
        assert_eq!(keep_tag(r"ui\icons\badge", " shield ").unwrap(), r"ui\icons\shield");
        assert!(keep_tag(r"ui\icons\badge", "no spaces").is_err());
    }

    #[test]
    fn kinds_have_sizes_folders_and_a_way_to_say_them() {
        assert_eq!(kind_ids(), "texture, icon, decal or sprite");
        assert_eq!(kind("icon").unwrap().size, (256, 256));
        assert!(kind("model").is_none());
        assert!(KINDS.iter().all(|k| !k.folder.is_empty() && !k.preface.is_empty()));
    }
}
