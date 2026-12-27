//! Render-only disc pack. No authored tag, package layer or network client.
//! The index switches atomically. Each immutable blob stands on its own.
use anyhow::{Context, Result, ensure};
use content::disc_mark;
use gfx::dxt::{self, BcKind};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub const DIR: &str = "disc-textures";
const MANIFEST: &str = "[package]\nformat = 1\nid = \"disc-textures\"\nname = \"Larger pictures\"\nbuilt_from_disc = true\n";
const LIMIT: usize = 384 << 20;

pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("No folder for file")?;
    fs::create_dir_all(dir)?;
    // A custom data root or symlink must not put disc pixels in a checkout.
    for parent in dir.canonicalize()?.ancestors() {
        ensure!(
            !parent.join(".git").try_exists()?,
            "Choose a data folder outside the Git checkout"
        );
    }
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

pub fn pixel_hash<T: AsRef<[u8]>>(faces: &[T]) -> String {
    let mut sha = Sha256::new();
    for face in faces {
        let bytes = face.as_ref();
        sha.update((bytes.len() as u64).to_le_bytes());
        sha.update(bytes);
    }
    format!("{:x}", sha.finalize())
}

pub fn tag_key(tag: &str) -> String {
    tag.trim_start_matches("bitm:")
        .replace('/', "\\")
        .to_ascii_lowercase()
}
fn key(map: &str, tag: &str, image: u32) -> String {
    format!(
        "{}:{image}:{}",
        map.to_ascii_lowercase().trim_end_matches(".map"),
        tag_key(tag)
    )
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub source: String,
    pub blob: String,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Index {
    pub entries: BTreeMap<String, Entry>,
}
impl Index {
    pub fn insert(&mut self, map: &str, tag: &str, image: u32, entry: Entry) {
        self.entries.insert(key(map, tag, image), entry);
    }
    pub fn install(&self, data: &Path) -> Result<()> {
        let dir = data.join(DIR);
        atomic(
            &dir.join("package.toml"),
            disc_mark::seal_toml(MANIFEST).as_bytes(),
        )?;
        atomic(
            &dir.join("index"),
            &disc_mark::seal(&serde_json::to_vec(self)?),
        )
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Selection {
    pub enabled: bool,
    pub excluded: BTreeSet<String>,
}
impl Selection {
    pub fn read(data: &Path) -> Result<Self> {
        let path = data.join(DIR).join("selection");
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        read_json(&path)
    }
    pub fn write(&self, data: &Path) -> Result<()> {
        atomic(
            &data.join(DIR).join("selection"),
            &disc_mark::seal(&serde_json::to_vec(self)?),
        )
    }
}
fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(64 << 20)
        .read_to_end(&mut bytes)?;
    Ok(serde_json::from_slice(disc_mark::open(&bytes)?)?)
}

pub struct Pack {
    data: PathBuf,
    index: Index,
    selection: Selection,
}
impl Pack {
    pub fn open(data: &Path) -> Result<Option<Self>> {
        let selection = Selection::read(data)?;
        if !selection.enabled {
            return Ok(None);
        }
        Self::read(data, selection)
    }
    /// Studio can compare even when display replacements are switched off.
    pub fn preview(data: &Path) -> Result<Option<Self>> {
        Self::read(data, Selection::default())
    }
    fn read(data: &Path, selection: Selection) -> Result<Option<Self>> {
        let dir = data.join(DIR);
        if !dir.join("index").try_exists()? {
            return Ok(None);
        }
        ensure!(
            fs::read_to_string(dir.join("package.toml"))? == disc_mark::seal_toml(MANIFEST),
            "Unknown picture pack"
        );
        let index = read_json(&dir.join("index"))?;
        Ok(Some(Self {
            data: data.to_owned(),
            index,
            selection,
        }))
    }
    pub fn contains(&self, map: &str, tag: &str, image: u32) -> bool {
        !self.selection.excluded.contains(&tag_key(tag))
            && self.index.entries.contains_key(&key(map, tag, image))
    }
    pub fn lookup_checked(
        &self,
        map: &str,
        tag: &str,
        image: u32,
        source_hash: &str,
    ) -> Result<Option<Texture>> {
        self.find(map, tag, image, Some(source_hash))
    }
    pub fn lookup(&self, map: &str, tag: &str, image: u32) -> Result<Option<Texture>> {
        self.find(map, tag, image, None)
    }
    fn find(
        &self,
        map: &str,
        tag: &str,
        image: u32,
        hash: Option<&str>,
    ) -> Result<Option<Texture>> {
        if self.selection.excluded.contains(&tag_key(tag)) {
            return Ok(None);
        }
        let Some(row) = self.index.entries.get(&key(map, tag, image)) else {
            return Ok(None);
        };
        if hash.is_some_and(|h| h != row.source) {
            return Ok(None);
        }
        Ok(Some(Texture::read(&self.data, &row.blob)?))
    }
}

#[derive(Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub bc3: bool,
    /// Faces in the decoder's order, each from level zero downwards.
    pub faces: Vec<Vec<Vec<u8>>>,
}

pub fn level_bytes(w: u32, h: u32, bc3: bool) -> usize {
    if bc3 {
        dxt::level_bytes(BcKind::Bc3, w, h)
    } else {
        w as usize * h as usize * 4
    }
}
pub fn blob_path(data: &Path, id: &str) -> Result<PathBuf> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid picture key"
    );
    Ok(data.join(DIR).join("pixels").join(&id[..2]).join(id))
}

impl Texture {
    pub fn rgba(&self, face: usize, mip: usize) -> Result<Vec<u8>> {
        let p = self
            .faces
            .get(face)
            .and_then(|f| f.get(mip))
            .context("No such face or mip")?;
        if !self.bc3 {
            return Ok(p.clone());
        }
        dxt::decode_level(
            BcKind::Bc3,
            p,
            (self.width >> mip).max(1),
            (self.height >> mip).max(1),
        )
        .map_err(|n| anyhow::anyhow!("BC3 needs {n} bytes"))
    }
    /// After the mark and digest, a fixed header and one zstd stream.
    /// No source bytes or tag records are stored.
    pub fn write(&self, data: &Path, id: &str) -> Result<u64> {
        let path = blob_path(data, id)?;
        let mips = self.faces.first().context("No faces")?.len();
        let mut bytes = disc_mark::seal(&[0; 32]);
        let start = bytes.len();
        bytes.extend(self.width.to_le_bytes());
        bytes.extend(self.height.to_le_bytes());
        bytes.extend([self.bc3 as u8, self.faces.len() as u8, mips as u8]);
        let raw: Vec<u8> = self.faces.iter().flatten().flatten().copied().collect();
        ensure!(raw.len() <= LIMIT, "Picture too large");
        bytes.extend(zstd::bulk::compress(&raw, 3)?);
        let digest = Sha256::new()
            .chain_update(id.as_bytes())
            .chain_update(&bytes[start..])
            .finalize();
        bytes[start - 32..start].copy_from_slice(&digest);
        atomic(&path, &bytes)?;
        Ok(bytes.len() as u64)
    }
    pub fn read(data: &Path, id: &str) -> Result<Self> {
        let path = blob_path(data, id)?;
        let mut file = fs::File::open(path)?;
        ensure!(
            file.metadata()?.len() <= (LIMIT + 4 * 1024 * 1024) as u64,
            "Picture file too large"
        );
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let b = disc_mark::open(&bytes)?;
        ensure!(b.len() >= 43, "Short picture");
        let (digest, b) = b.split_at(32);
        let expected = Sha256::new()
            .chain_update(id.as_bytes())
            .chain_update(b)
            .finalize();
        ensure!(digest == &expected[..], "Damaged picture");
        let width = u32::from_le_bytes(b[0..4].try_into()?);
        let height = u32::from_le_bytes(b[4..8].try_into()?);
        let (bc3, count, mips) = (b[8] != 0, b[9], b[10]);
        ensure!(
            (1..=8192).contains(&width)
                && (1..=8192).contains(&height)
                && matches!(count, 1 | 6)
                && mips > 0
                && u32::from(mips) <= 1 + width.max(height).ilog2()
                && b[8] <= 1,
            "Invalid picture shape"
        );
        let sizes: Vec<_> = (0..mips)
            .map(|i| level_bytes((width >> i).max(1), (height >> i).max(1), bc3))
            .collect();
        let total = sizes
            .iter()
            .sum::<usize>()
            .checked_mul(count as usize)
            .context("Picture too large")?;
        ensure!(total <= LIMIT, "Picture too large");
        let raw = zstd::bulk::decompress(&b[11..], total)?;
        ensure!(raw.len() == total, "Short mip chain");
        let mut src = raw.as_slice();
        let mut faces = Vec::new();
        for _ in 0..count {
            let mut face = Vec::new();
            for &n in &sizes {
                let (pixels, rest) = src.split_at(n);
                face.push(pixels.to_vec());
                src = rest;
            }
            faces.push(face);
        }
        Ok(Self {
            width,
            height,
            bc3,
            faces,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::disc_mark::Way;
    #[test]
    fn disabled_stale_excluded_or_damaged_pixels_do_not_replace_the_disc() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let id = "f".repeat(64);
        let path = blob_path(root, &id)?;
        let tex = Texture {
            width: 2,
            height: 2,
            bc3: false,
            faces: vec![vec![vec![127; 16], vec![128; 4]]],
        };
        tex.write(root, &id)?;
        let mut index = Index::default();
        index.insert(
            "isle",
            "stone/grey",
            0,
            Entry {
                source: "abc".into(),
                blob: id,
            },
        );
        index.install(root)?;
        assert!(Pack::open(root)?.is_none());
        let mut use_it = Selection {
            enabled: true,
            ..Default::default()
        };
        use_it.write(root)?;
        let pack = Pack::open(root)?.unwrap();
        assert!(
            pack.lookup_checked("isle", "stone/grey", 0, "wrong")?
                .is_none()
        );
        assert_eq!(
            pack.lookup_checked("ISLE.map", "stone\\grey", 0, "abc")?
                .unwrap()
                .rgba(0, 1)?,
            vec![128; 4]
        );
        use_it.excluded.insert(tag_key("stone/grey"));
        use_it.write(root)?;
        assert!(
            Pack::open(root)?
                .unwrap()
                .lookup("isle", "stone/grey", 0)?
                .is_none()
        );
        let manifest = content::package::Manifest::from_toml(&disc_mark::seal_toml(MANIFEST))?;
        assert!(manifest.package.built_from_disc);
        for file in [
            path.clone(),
            root.join(DIR).join("index"),
            root.join(DIR).join("selection"),
            root.join(DIR).join("package.toml"),
        ] {
            let b = fs::read(file)?;
            for way in [
                Way::Publish,
                Way::Upload,
                Way::Export,
                Way::Lab,
                Way::CloudSave,
            ] {
                assert!(disc_mark::check("renamed", &b, way).is_err());
            }
        }
        fs::write(path, disc_mark::seal(&[0; 64]))?;
        assert!(pack.lookup("isle", "stone/grey", 0).is_err());
        assert!(blob_path(root, "../../../other").is_err());
        Ok(())
    }
}
