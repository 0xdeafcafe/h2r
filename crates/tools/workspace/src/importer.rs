//! The importers' one signature (docs/tools/workspace/tag-workspace.md, "Authoring
//! and importing"): an [`Importer`] takes a source file and [`Options`] and
//! gives the [`Imported`] item that builds the tag, or refuses by name
//! ([`ImportRefusal`]). The WAV importer ([`WavImporter`], the writer of
//! [`crate::import`]) and the PNG importer ([`PngImporter`], the decoder of
//! the `bitmap` builder) sit behind it. `h2 tags import` and Studio's
//! `import.sound`, `import.bitmap` and the file drop all call them, then
//! [`into_package`].
//!
//! The tag itself is written by the package's build: a `snd!`'s rows join
//! the map's sound gestalt and a `bitm`'s pixels are raw resources, neither
//! of which has a loose form yet. What an importer checks is what that
//! build will write, and its [`Imported::summary`] says so.
use hostfs::PathExt;
use std::path::Path;

use content::package::{Item, Kind as ItemKind, LOCK_FILE, MANIFEST_FILE, Manifest, Maps};
use map::FourCC;
use serde_json::{Value, json};
use tags::repo::TagKey;

use crate::import::{DEFAULT_CLASS, class_of, encode, heard, read_wav, sidecar_path, speaks};
use crate::picture_output::format_name;
use crate::stored_picture::{Stored, bytes_of, shape, with_planes};

/// Why an importer or the write into a package stopped, by what is at fault.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportRefusal {
    /// A parameter is wrong (a tag path, a class).
    Params(String),
    /// The source or the package cannot take it (not a PNG, a tag the
    /// package adds already).
    Refused(String),
    /// A file did not read or write.
    Failed(String),
}

impl ImportRefusal {
    /// The reason.
    pub fn message(&self) -> &str {
        match self {
            Self::Params(m) | Self::Refused(m) | Self::Failed(m) => m,
        }
    }
}

impl std::fmt::Display for ImportRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for ImportRefusal {}

/// What the caller chooses for an import.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// The new tag's path (`sounds\boing`).
    pub tag: String,
    /// A sound class, by name or number (the WAV importer; others ignore it).
    pub class: Option<String>,
}

/// What an importer made from a source: the package item that builds the
/// tag, with the source bytes it reads.
#[derive(Debug, Clone)]
pub struct Imported {
    /// The tag the item adds.
    pub key: TagKey,
    /// The item's kind.
    pub kind: ItemKind,
    /// Where the source goes in the package, `/`-separated.
    pub source: String,
    /// The source file, copied unchanged.
    pub bytes: Vec<u8>,
    /// A `data` item beside the source: its path and its text.
    pub sidecar: Option<(String, String)>,
    /// What the build will write, for a caller to show.
    pub summary: Value,
}

/// A function from one of our source files to the tag it makes.
pub trait Importer: Sync {
    /// The importer's name, for a message.
    fn name(&self) -> &'static str;
    /// Whether `file`'s extension is one this importer reads.
    fn accepts(&self, file: &Path) -> bool;
    /// The tag path for a file called `stem` when the caller names none.
    fn default_tag(&self, stem: &str) -> String;
    /// Check `bytes` (the content of `file`) and make the item. A source the
    /// importer cannot read is a refusal that names why.
    fn import(
        &self,
        file: &Path,
        bytes: &[u8],
        options: &Options,
    ) -> Result<Imported, ImportRefusal>;
}

/// Every importer.
pub const IMPORTERS: [&dyn Importer; 2] = [&WavImporter, &PngImporter];

/// The importer for `file`, by its extension.
pub fn importer_for(file: &Path) -> Option<&'static dyn Importer> {
    IMPORTERS.iter().copied().find(|i| i.accepts(file))
}

/// A WAV as a `snd!`.
pub struct WavImporter;
/// A PNG as a `bitm`.
pub struct PngImporter;

fn has_extension(file: &Path, ext: &str) -> bool {
    file.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
}

/// `tag` as a tag path: `/` becomes `\`, and it is not empty, rooted,
/// climbing or holding a NUL.
pub fn clean_tag(tag: &str) -> Result<String, ImportRefusal> {
    let tag = tag.trim().replace('/', "\\");
    if tag.is_empty() || tag.contains("..") || tag.starts_with('\\') || tag.contains('\0') {
        return Err(ImportRefusal::Params(format!("{tag:?} is not a tag path")));
    }
    Ok(tag)
}

/// The characters of a tag's last segment a file name keeps.
pub fn file_stem(tag: &str, fallback: &str) -> String {
    let leaf = tag.rsplit('\\').next().unwrap_or(tag);
    let s: String = leaf
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if s.is_empty() { fallback.into() } else { s }
}

impl Importer for WavImporter {
    fn name(&self) -> &'static str {
        "wav"
    }

    fn accepts(&self, file: &Path) -> bool {
        has_extension(file, "wav")
    }

    fn default_tag(&self, stem: &str) -> String {
        format!("sounds\\{stem}")
    }

    fn import(
        &self,
        file: &Path,
        bytes: &[u8],
        options: &Options,
    ) -> Result<Imported, ImportRefusal> {
        use ImportRefusal::{Params, Refused};
        let tag = clean_tag(&options.tag)?;
        let class = options
            .class
            .as_deref()
            .map(|c| class_of(c).map(|n| (c.trim().to_owned(), n)))
            .transpose()
            .map_err(|e| Params(format!("class: {e}")))?;
        let clip = read_wav(bytes).map_err(|e| Refused(format!("{}: {e}", file.display())))?;
        let encoded = encode(&clip).map_err(|e| Refused(format!("{}: {e}", file.display())))?;
        let source = format!("sounds/{}.wav", file_stem(&tag, "sound"));
        let spoken = class.as_ref().is_some_and(|(_, n)| speaks(*n));
        let sidecar = class
            .as_ref()
            .map(|(name, n)| -> Result<_, ImportRefusal> {
                // A line somebody says comes with the mouth heard in it.
                let mouth = match speaks(*n) {
                    true => heard(&clip).map_err(|e| Refused(format!("{}: {e}", file.display())))?,
                    false => sound_edit::Mouth::default(),
                };
                let doc = sound_edit::SoundDoc { class: Some(name.clone()), mouth, ..Default::default() };
                Ok((sidecar_path(&source), doc.to_yaml()))
            })
            .transpose()?;
        Ok(Imported {
            key: TagKey::new(FourCC(*b"snd!"), tag.clone()),
            kind: ItemKind::Sound,
            source,
            bytes: bytes.to_vec(),
            summary: json!({
                "tag": format!("tag:snd!:{tag}"),
                "class": class.map(|(_, n)| n).unwrap_or(DEFAULT_CLASS),
                "from": {"rate": clip.rate, "channels": clip.channels, "frames": clip.frames()},
                "rate": encoded.rate,
                "frames": encoded.frames,
                "duration_ms": encoded.frames as u64 * 1000 / u64::from(encoded.rate),
                "bytes": encoded.adpcm.len(),
                "mouth": spoken,
            }),
            sidecar,
        })
    }
}

impl Importer for PngImporter {
    fn name(&self) -> &'static str {
        "png"
    }

    fn accepts(&self, file: &Path) -> bool {
        has_extension(file, "png")
    }

    fn default_tag(&self, stem: &str) -> String {
        format!("bitmaps\\{stem}")
    }

    fn import(
        &self,
        file: &Path,
        bytes: &[u8],
        options: &Options,
    ) -> Result<Imported, ImportRefusal> {
        let tag = clean_tag(&options.tag)?;
        let pic = crate::bitmap::decode(bytes)
            .map_err(|e| ImportRefusal::Refused(format!("{}: {e}", file.display())))?;
        let size = [u32::from(pic.width), u32::from(pic.height)];
        let stored = Stored::usual(&tag, size);
        let image = with_planes(&pic, crate::bumps::lent().as_deref(), |p| shape(size, stored, p)).map_err(ImportRefusal::Refused)?.0;
        let bytes_kept = bytes_of(&image).map_err(ImportRefusal::Refused)?;
        Ok(Imported {
            key: TagKey::new(FourCC(*b"bitm"), tag.clone()),
            kind: ItemKind::Bitmap,
            source: format!("bitmaps/{}.png", file_stem(&tag, "bitmap")),
            bytes: bytes.to_vec(),
            sidecar: None,
            summary: json!({
                "tag": format!("tag:bitm:{tag}"),
                "width": pic.width,
                "height": pic.height,
                "format": format_name(image.format),
                "mips": image.mip_count + 1,
                "bytes": bytes_kept,
                "class": "shape",
            }),
        })
    }
}

/// Write `imported` into the local package at `dir`: the source (and the
/// sidecar) copied in, the item (and the sidecar's `data` item) added to the
/// manifest, the lock following the files. `package` is only for a
/// message. Answers the item's index. Nothing stays written on a refusal
/// after the first file.
pub fn into_package(
    dir: &Path,
    package: &str,
    imported: &Imported,
) -> Result<usize, ImportRefusal> {
    use ImportRefusal::{Failed, Refused};
    let manifest_path = dir.join(MANIFEST_FILE);
    let text = hostfs::read_to_string(&manifest_path)
        .map_err(|e| Failed(format!("{}: {e}", manifest_path.display())))?;
    let mut manifest = Manifest::from_toml(&text)
        .map_err(|e| Failed(format!("{}: {e}", manifest_path.display())))?;
    if manifest
        .items
        .iter()
        .any(|i| crate::added_tag(i).as_ref() == Some(&imported.key))
    {
        return Err(Refused(format!(
            "package {package:?} adds {}:{} already",
            imported.key.group, imported.key.path
        )));
    }
    let target = dir.join(&imported.source);
    if target.fs_exists() {
        return Err(Refused(format!("{} exists", target.display())));
    }
    let mut written: Vec<std::path::PathBuf> = Vec::new();
    let undo = |written: &[std::path::PathBuf], e: String| {
        for f in written {
            let _ = hostfs::remove_file(f);
        }
        Failed(e)
    };
    let put = |written: &mut Vec<std::path::PathBuf>,
               path: std::path::PathBuf,
               bytes: &[u8]|
     -> Result<(), ImportRefusal> {
        if let Some(d) = path.parent() {
            hostfs::create_dir_all(d).map_err(|e| Failed(format!("{}: {e}", d.display())))?;
        }
        hostfs::write(&path, bytes).map_err(|e| Failed(format!("{}: {e}", path.display())))?;
        written.push(path);
        Ok(())
    };
    put(&mut written, target, &imported.bytes)?;
    let item = manifest.items.len();
    manifest.items.push(Item {
        kind: imported.kind,
        inputs: Vec::new(),
        source: Some(imported.source.clone()),
        tag: Some(imported.key.path.clone()),
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    });
    if let Some((path, text)) = &imported.sidecar {
        put(&mut written, dir.join(path), text.as_bytes())
            .map_err(|e| undo(&written, e.to_string()))?;
        manifest.items.push(Item {
            kind: ItemKind::Data,
            inputs: Vec::new(),
            source: Some(path.clone()),
            tag: None,
            maps: Maps::default(),
            replaces: None,
            was: None,
            like: None,
            preset: None,
        });
    }
    manifest
        .validate()
        .map_err(|e| undo(&written, e.to_string()))?;
    let now = manifest.to_toml_over(&text).map_err(|e| undo(&written, e.to_string()))?;
    hostfs::write(&manifest_path, now)
        .map_err(|e| undo(&written, format!("{}: {e}", manifest_path.display())))?;
    // The lock follows the files, as `package.check` expects.
    let loaded = crate::Loaded::from_dir(dir).map_err(|e| Failed(e.to_string()))?;
    hostfs::write(dir.join(LOCK_FILE), loaded.package.lock.to_toml())
        .map_err(|e| Failed(format!("{LOCK_FILE}: {e}")))?;
    Ok(item)
}
