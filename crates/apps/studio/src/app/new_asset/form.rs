//! What New picture asks before a picture is made or brought in: the kinds
//! there are, the name and the tag, and the package it is kept in.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use ::tags::repo::TagKey;
use ::workspace::importer::{clean_tag, file_stem};
use content::package::{MANIFEST_FILE, Manifest, short_path};
use hostfs::PathExt;
use timeline::host_clock::Instant;

#[cfg(feature = "native")]
use super::Pending;
use crate::app::App;
use crate::app::into_package::{CopyRefusal, own_path_in, package_dir, refusal};
#[cfg(feature = "native")]
use crate::imagegen::Alpha;

mod staging;
pub use staging::Staged;

/// One thing the window can make.
pub struct AssetKind {
    pub id: &'static str,
    pub label: &'static str,
    pub about: &'static str,
    /// The size the picture is made at, in pixels.
    pub size: (u32, u32),
    /// Opaque, or with a transparent background: what the generator is asked
    /// for.
    #[cfg(feature = "native")]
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
        #[cfg(feature = "native")]
        alpha: Alpha::Opaque,
        folder: "textures",
        preface: "A seamless, tileable game texture, square, evenly lit from the front with no baked shadows, no text, no border, filling the whole picture.",
    },
    AssetKind {
        id: "icon",
        label: "Icon",
        about: "A bold symbol for a menu or the HUD, on a clear background",
        size: (256, 256),
        #[cfg(feature = "native")]
        alpha: Alpha::Auto,
        folder: "ui\\icons",
        preface: "A flat, bold, high-contrast game interface icon, centred on a transparent background, with no text.",
    },
    AssetKind {
        id: "decal",
        label: "Decal",
        about: "A mark laid on a surface: scorch, stencil, graffiti, grime",
        size: (512, 512),
        #[cfg(feature = "native")]
        alpha: Alpha::Auto,
        folder: "decals",
        preface: "A decal to lay on a surface, centred on a transparent background, soft edges where it should fade, no text unless asked.",
    },
    AssetKind {
        id: "sprite",
        label: "Sprite",
        about: "A picture for effects and particles: smoke, spark, glow",
        size: (256, 256),
        #[cfg(feature = "native")]
        alpha: Alpha::Auto,
        folder: "effects\\sprites",
        preface: "A game effect sprite, centred on a transparent background, fading out toward the edges, no text.",
    },
];

/// Kinds named in the docs and the API's refusals, not made here: Codex
/// makes pictures, and a model needs a mesh.
pub const NOT_MADE: &[(&str, &str)] = &[(
    "model",
    "New picture makes textures. Use Build it with AI on the Model step (asset.model.build) or bring in a mesh with import.model",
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

/// What a made file becomes in a package.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Made {
    #[default]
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
    let dir = package_dir(data_root, package)?;
    let path = dir.join(MANIFEST_FILE);
    let fail = |e: String| Failed(format!("{}: {e}", path.display()));
    let text = hostfs::read_to_string(&path).map_err(|e| fail(e.to_string()))?;
    let manifest = Manifest::from_toml(&text).map_err(|e| fail(e.to_string()))?;
    if manifest.items.iter().any(|i| ::workspace::added_tag(i).as_ref() == Some(key)) {
        return Err(Refused(format!("package {package:?} adds {}:{} already", key.group, key.path)));
    }
    if dir.join(file).fs_exists() {
        return Err(Refused(format!("{} exists", dir.join(file).display())));
    }
    Ok(dir)
}

/// Checks `tag` against local package `package` as Keep will, writing
/// nothing: the tag path (in the package's own folder), the package and [`package_room`].
pub fn check_target(data_root: &Path, package: &str, made: Made, tag: &str) -> Result<Target, String> {
    let tag = clean_tag(tag).map_err(|e| keep_words(&refusal(e)))?;
    let dir = package_dir(data_root, package).map_err(|e| keep_words(&e))?;
    let tag = own_path_in(&dir, &tag).map_err(|e| keep_words(&e))?;
    let (group, folder, ext) = match made {
        Made::Bitmap => (*b"bitm", "bitmap", "png"),
        Made::Sound => (*b"snd!", "sound", "wav"),
    };
    let key = TagKey::new(map::FourCC(group), tag.clone());
    let file = format!("{folder}s/{}.{ext}", file_stem(&tag, folder));
    let dir = package_room(data_root, package, &key, &file).map_err(|e| keep_words(&e))?;
    Ok(Target { tag: format!("{} {}", key.group, short_path(&tag)), file, dir })
}

/// How long a [`check_target`] answer is shown before the disk is read again.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// [`check_target`] for a window that asks every frame: the last answer
/// until the question changes or it is old.
#[derive(Default)]
pub struct TargetCheck {
    asked: Option<(Instant, PathBuf, String, Made, String)>,
    answer: Option<Result<Target, String>>,
}

impl TargetCheck {
    pub fn get(&mut self, data_root: &Path, package: &str, made: Made, tag: &str) -> Result<Target, String> {
        let same = self.asked.as_ref().is_some_and(|(at, data, p, m, t)| {
            at.elapsed() < CHECK_EVERY && data.as_path() == data_root && p == package && *m == made && t == tag
        });
        if !same {
            self.asked = Some((Instant::now(), data_root.to_owned(), package.to_owned(), made, tag.to_owned()));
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
#[derive(Clone, Debug, Default)]
pub(crate) struct PackageDraft {
    pub creating: bool,
    pub query: String,
    pub name: String,
    pub error: Option<String>,
    pub missing: Option<String>,
}

/// The window's fields.
#[derive(Clone, Debug, Default)]
pub struct Form {
    pub open: bool,
    pub kind: usize,
    pub prompt: String,
    pub name: String,
    pub package: String,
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
    pub staged: Option<Staged>,
    staged_revision: u64,
    staged_check: RefCell<TargetCheck>,
    #[cfg(feature = "native")]
    pub made: Vec<Pending>,
}

#[cfg(feature = "native")]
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
pub(super) fn clean_name(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() || n.len() > 48 || !n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err(format!("name {n:?}: letters, digits, _ and - only, at most 48"));
    }
    Ok(n.to_owned())
}

impl App {
    /// The local packages a picture can be kept in, by id.
    pub fn new_asset_packages(&self) -> Vec<String> {
        let listed = crate::app::package_doc::list(&self.data_root());
        listed["packages"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["editable"] == true)
            .filter_map(|p| p["id"].as_str().map(str::to_owned))
            .collect()
    }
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

    fn picture_draft() -> (tempfile::TempDir, App, PathBuf, Vec<u8>) {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        let source = temp.path().join("Relay Paint.png");
        let rgba = [10, 20, 30, 128].repeat(8 * 4);
        std::fs::write(&source, bitmap_edit::encode_png(8, 4, &rgba).unwrap()).unwrap();
        let mut app = App::new();
        app.set_data_root(data);
        (temp, app, source, rgba)
    }

    #[test]
    fn staging_writes_nothing_and_keep_opens_the_previewed_pixels() {
        let (_temp, mut app, source, rgba) = picture_draft();
        let root = app.data_root().join(::workspace::PACKAGES_DIR);
        app.stage_picture(&source).unwrap();
        let staged = app.new_asset.staged.as_ref().unwrap();
        assert_eq!((staged.file.as_str(), staged.width, staged.height), ("Relay Paint.png", 8, 4));
        assert_eq!(staged.format, "PNG");
        assert!(staged.alpha);
        assert_eq!(staged.rgba.as_ref(), rgba.as_slice());
        let revision = staged.revision;
        assert_eq!(app.new_asset.form.name, "relay_paint");
        assert_eq!(app.staged_package(), "scratch");
        assert_eq!(app.staged_target().unwrap(), r"textures\relay_paint");
        assert!(!root.join("scratch").exists());

        app.new_asset.form.name = "relay_badge".to_owned();
        app.new_asset.form.kind = KINDS.iter().position(|k| k.id == "icon").unwrap();
        assert_eq!(app.staged_target().unwrap(), r"ui\icons\relay_badge");
        std::fs::remove_file(&source).unwrap();
        app.keep_staged_picture().unwrap();
        assert!(app.new_asset.staged.is_none());

        let own = app.own_picture(app.visible_doc().unwrap()).unwrap();
        assert_eq!(own.package, "scratch");
        assert_eq!(own.tag, r"bitm:halo2\user\unsorted-00000001\ui\icons\relay_badge");
        let saved = std::fs::read(root.join("scratch").join(own.source)).unwrap();
        assert_eq!(crate::app::picture_files::read(&saved).unwrap().rgba, rgba);

        let opaque = [10, 20, 30, 255].repeat(8 * 4);
        std::fs::write(&source, bitmap_edit::encode_png(8, 4, &opaque).unwrap()).unwrap();
        app.stage_picture(&source).unwrap();
        let staged = app.new_asset.staged.as_ref().unwrap();
        assert!(!staged.alpha);
        assert!(staged.revision > revision);
    }

    #[test]
    fn keep_checks_for_a_new_collision_and_retains_the_draft() {
        let (_temp, mut app, source, _) = picture_draft();
        let package = app.data_root().join(::workspace::PACKAGES_DIR).join("mine");
        std::fs::create_dir_all(package.join("bitmaps")).unwrap();
        let manifest = "[package]\nformat = 1\nid = \"mine\"\nname = \"Mine\"\nspace = \"mine-00000001\"\n";
        std::fs::write(package.join(MANIFEST_FILE), manifest).unwrap();
        app.stage_picture(&source).unwrap();
        app.new_asset.form.package = "gone".into();
        assert!(app.staged_target().unwrap_err().contains("no package"));
        app.new_asset.form.package = "mine".into();
        assert_eq!(app.staged_package(), "mine");
        assert_eq!(app.staged_target().unwrap(), r"textures\relay_paint");

        let path = package.join("bitmaps/relay_paint.png");
        let bytes = bitmap_edit::encode_png(8, 4, &[55; 8 * 4 * 4]).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        assert!(app.keep_staged_picture().unwrap_err().contains("exists"));
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        assert_eq!(std::fs::read_to_string(package.join(MANIFEST_FILE)).unwrap(), manifest);
        assert!(app.new_asset.staged.is_some());
    }

    #[test]
    fn disc_marked_and_damaged_pictures_leave_the_current_preview() {
        let (temp, mut app, source, _) = picture_draft();
        app.stage_picture(&source).unwrap();
        let staged = app.new_asset.staged.clone().unwrap();
        let marked = temp.path().join("Disc.png");
        let png = std::fs::read(&source).unwrap();
        std::fs::write(&marked, content::disc_mark::seal_png(&png).unwrap()).unwrap();
        assert!(app.stage_picture(&marked).unwrap_err().contains("built from your disc"));

        std::fs::write(&source, b"damaged").unwrap();
        assert!(app.stage_picture(&source).is_err());
        let current = app.new_asset.staged.as_ref().unwrap();
        assert_eq!(current.revision, staged.revision);
        assert!(std::sync::Arc::ptr_eq(&current.rgba, &staged.rgba));
        assert_eq!(app.new_asset.form.name, "relay_paint");
    }
}
