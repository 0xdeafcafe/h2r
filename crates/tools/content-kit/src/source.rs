//! The models' source: `content/pogo/models/<style>.yaml`, a parametric description
//! (nodes, markers, and parts built from lathes, sweeps and boxes), read
//! with every unknown key refused. [`crate::mesh`] turns it into triangles.
//!
//! Every position in a source is in model space: the frame node's, world
//! units, +X forward, +Y left, +Z up, the origin the right grip
//! (the `rig` of the manifest). A part's vertices move with the one node it names.
//!
//! The `pogo` package's files ([`Files`]) are built in ([`BAKED`], what the
//! player's boot and a tool outside a checkout read) or read from a folder
//! (a checkout's [`DIR`]); both give the same files by path in the package.

use hostfs::PathExt;
use anyhow::{Context, bail, ensure};
use serde::Deserialize;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::Style;
use crate::atlas::Manifest;

/// The `pogo` package's folder in a checkout.
pub const DIR: &str = "content/pogo";

/// The `pogo` package's files, built in, by path in the package: its
/// `package.toml` and every file it names.
pub const BAKED: &[(&str, &[u8])] = &[
    ("package.toml", include_bytes!("../../../../content/pogo/package.toml")),
    ("kit.yaml", include_bytes!("../../../../content/pogo/kit.yaml")),
    ("data/poses.yaml", include_bytes!("../../../../content/pogo/data/poses.yaml")),
    ("models/unsc.yaml", include_bytes!("../../../../content/pogo/models/unsc.yaml")),
    ("models/unsc.png", include_bytes!("../../../../content/pogo/models/unsc.png")),
    ("models/covenant.yaml", include_bytes!("../../../../content/pogo/models/covenant.yaml")),
    ("models/covenant.png", include_bytes!("../../../../content/pogo/models/covenant.png")),
    ("models/forerunner.yaml", include_bytes!("../../../../content/pogo/models/forerunner.yaml")),
    ("models/forerunner.png", include_bytes!("../../../../content/pogo/models/forerunner.png")),
    ("sounds/compress.wav", include_bytes!("../../../../content/pogo/sounds/compress.wav")),
    ("sounds/spring.wav", include_bytes!("../../../../content/pogo/sounds/spring.wav")),
    ("sounds/settle.wav", include_bytes!("../../../../content/pogo/sounds/settle.wav")),
    ("tags/pogo_unsc.weap.yaml", include_bytes!("../../../../content/pogo/tags/pogo_unsc.weap.yaml")),
    ("tags/pogo_covenant.weap.yaml", include_bytes!("../../../../content/pogo/tags/pogo_covenant.weap.yaml")),
    ("tags/pogo_forerunner.weap.yaml", include_bytes!("../../../../content/pogo/tags/pogo_forerunner.weap.yaml")),
    ("tags/camera.pgcm.yaml", include_bytes!("../../../../content/pogo/tags/camera.pgcm.yaml")),
];

/// A file of [`BAKED`].
fn baked(path: &str) -> &'static [u8] {
    BAKED
        .iter()
        .find(|(p, _)| *p == path)
        .map(|(_, b)| *b)
        .unwrap_or_else(|| panic!("{DIR}/{path} is not built in"))
}

/// Where the `pogo` package's files are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Files {
    /// [`BAKED`].
    Baked,
    /// A folder holding the package: a checkout's [`DIR`].
    Dir(PathBuf),
}

impl Files {
    /// The package's folder in the checkout at `repo`.
    pub fn in_checkout(repo: &Path) -> Files {
        Files::Dir(repo.join(DIR))
    }

    /// Where the files are, for a message or a fingerprint.
    pub fn describe(&self) -> String {
        match self {
            Files::Baked => "built in".to_owned(),
            Files::Dir(dir) => dir.display().to_string(),
        }
    }

    /// Every file, by path in the package (`/`-separated; a folder's hidden
    /// files are skipped). A folder's `kit.yaml` must be the built-in one:
    /// the builders read the regions and the rig from [`manifest`].
    pub fn read(&self) -> anyhow::Result<BTreeMap<String, Vec<u8>>> {
        match self {
            Files::Baked => Ok(BAKED
                .iter()
                .map(|(p, b)| ((*p).to_owned(), b.to_vec()))
                .collect()),
            Files::Dir(dir) => {
                let mut out = BTreeMap::new();
                files_under(dir, dir, &mut out)?;
                let kit = out
                    .get("kit.yaml")
                    .with_context(|| format!("{}: no kit.yaml", dir.display()))?;
                ensure!(
                    kit.as_slice() == baked("kit.yaml"),
                    "{}/kit.yaml is not the manifest built into this build, which the model builder reads: build the tools again after changing it",
                    dir.display()
                );
                Ok(out)
            }
        }
    }
}

fn files_under(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) -> anyhow::Result<()> {
    let mut entries: Vec<PathBuf> = hostfs::read_dir(dir)
        .with_context(|| dir.display().to_string())?
        .map(|e| e.map(|e| e.path()))
        .collect::<Result<_, _>>()
        .with_context(|| dir.display().to_string())?;
    entries.sort();
    for p in entries {
        let hidden = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with('.'));
        if hidden {
            continue;
        }
        if p.fs_is_dir() {
            files_under(root, &p, out)?;
        } else {
            let rel = p
                .strip_prefix(root)
                .expect("under the package")
                .to_string_lossy()
                .replace('\\', "/");
            let bytes = hostfs::read(&p).with_context(|| p.display().to_string())?;
            out.insert(rel, bytes);
        }
    }
    Ok(())
}

/// The item manifest, `content/pogo/kit.yaml`: the atlas size and the
/// regions a part names ([`crate::atlas`]).
pub fn manifest() -> &'static Manifest {
    static M: OnceLock<Manifest> = OnceLock::new();
    M.get_or_init(|| {
        let text = std::str::from_utf8(baked("kit.yaml")).expect("content/pogo/kit.yaml is text");
        Manifest::parse(text).expect("content/pogo/kit.yaml is a manifest")
    })
}

/// The atlas size, pixels.
pub fn atlas_size() -> (u16, u16) {
    manifest().atlas.size()
}

/// The atlas regions a part names, in pixels (x0, y0, x1, y1): the table
/// `content-gen pogo-atlas` paints and `content/pogo/README.md` lists.
pub fn regions() -> Vec<(&'static str, [u16; 4])> {
    manifest().atlas.regions()
}

/// A region's rectangle in texture coordinates (u0, v0, u1, v1), inset.
pub fn region(name: &str) -> Option<[f32; 4]> {
    manifest().atlas.region(name)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The model's name (the `mode` tag's string ID).
    pub name: String,
    /// The atlas the parts' regions are in: the style's id.
    pub atlas: String,
    pub nodes: Vec<Node>,
    pub markers: Vec<Marker>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub name: String,
    /// The parent node's name; none for the root.
    #[serde(default)]
    pub parent: Option<String>,
    /// Where the node is, model space.
    pub at: [f32; 3],
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marker {
    pub name: String,
    pub node: String,
    /// Where the marker is, model space.
    pub at: [f32; 3],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shade {
    /// Neighbouring faces share normals unless they meet at a crease.
    #[default]
    Smooth,
    /// Every face has its own normal.
    Flat,
}

/// One part: in the file, a map with exactly one of the keys `lathe`,
/// `sweep` and `box`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "PartEntry")]
pub enum Part {
    Lathe(Lathe),
    Sweep(Sweep),
    Box(BoxPart),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PartEntry {
    #[serde(default)]
    lathe: Option<Lathe>,
    #[serde(default)]
    sweep: Option<Sweep>,
    #[serde(default, rename = "box")]
    boxed: Option<BoxPart>,
}

impl TryFrom<PartEntry> for Part {
    type Error = String;
    fn try_from(e: PartEntry) -> Result<Self, String> {
        match (e.lathe, e.sweep, e.boxed) {
            (Some(p), None, None) => Ok(Part::Lathe(p)),
            (None, Some(p), None) => Ok(Part::Sweep(p)),
            (None, None, Some(p)) => Ok(Part::Box(p)),
            _ => Err("a part is exactly one of lathe, sweep and box".into()),
        }
    }
}

/// A profile of (radius, distance along the axis) points turned about an
/// axis line.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lathe {
    /// What the part is, for the reader.
    #[serde(default)]
    pub what: String,
    pub node: String,
    pub region: String,
    /// A point on the axis.
    pub origin: [f32; 3],
    /// The axis direction.
    #[serde(default = "up")]
    pub axis: [f32; 3],
    pub segments: u32,
    pub profile: Vec<[f32; 2]>,
    /// The profile is a loop (a ring's section): its last point joins its
    /// first.
    #[serde(default)]
    pub closed: bool,
    /// Close an open profile's ends onto the axis.
    #[serde(default)]
    pub caps: bool,
    #[serde(default)]
    pub shade: Shade,
}

/// A section drawn in the plane across a path and carried along it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sweep {
    #[serde(default)]
    pub what: String,
    pub node: String,
    pub region: String,
    pub section: Section,
    pub path: Vec<[f32; 3]>,
    /// The section's scale at each path point; 1 everywhere when empty.
    #[serde(default)]
    pub scales: Vec<f32>,
    /// Close both ends.
    #[serde(default = "yes")]
    pub caps: bool,
    #[serde(default)]
    pub shade: Shade,
}

/// A sweep's section: in the file, a map with exactly one of the keys
/// `circle` and `polygon`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(try_from = "SectionEntry")]
pub enum Section {
    Circle(Circle),
    /// Points going anticlockwise.
    Polygon(Vec<[f32; 2]>),
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Circle {
    pub radius: f32,
    pub sides: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SectionEntry {
    #[serde(default)]
    circle: Option<Circle>,
    #[serde(default)]
    polygon: Option<Vec<[f32; 2]>>,
}

impl TryFrom<SectionEntry> for Section {
    type Error = String;
    fn try_from(e: SectionEntry) -> Result<Self, String> {
        match (e.circle, e.polygon) {
            (Some(c), None) => Ok(Section::Circle(c)),
            (None, Some(p)) => Ok(Section::Polygon(p)),
            _ => Err("a section is exactly one of circle and polygon".into()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoxPart {
    #[serde(default)]
    pub what: String,
    pub node: String,
    pub region: String,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// The width cut off every edge; 0 leaves them sharp.
    #[serde(default)]
    pub bevel: f32,
}

fn up() -> [f32; 3] {
    [0.0, 0.0, 1.0]
}

fn yes() -> bool {
    true
}

impl Part {
    pub fn node(&self) -> &str {
        match self {
            Part::Lathe(p) => &p.node,
            Part::Sweep(p) => &p.node,
            Part::Box(p) => &p.node,
        }
    }

    pub fn region(&self) -> &str {
        match self {
            Part::Lathe(p) => &p.region,
            Part::Sweep(p) => &p.region,
            Part::Box(p) => &p.region,
        }
    }
}

/// A style's source text, as built in ([`BAKED`]).
pub fn text(style: Style) -> &'static str {
    let path = format!("models/{}.yaml", style.id());
    std::str::from_utf8(baked(&path)).unwrap_or_else(|e| panic!("{DIR}/{path}: {e}"))
}

/// A style's atlas, as built in ([`BAKED`]): the PNG file's bytes (a Git
/// LFS pointer in a checkout without LFS, which [`crate::texture::decode`]
/// names).
pub fn atlas(style: Style) -> &'static [u8] {
    baked(&format!("models/{}.png", style.id()))
}

/// Parses and checks a source: the manifest's nodes in order, at most
/// (the root first, each next one the child the manifest names), every part
/// and marker on a node the source has, every region one of [`regions`].
pub fn parse(text: &str) -> anyhow::Result<Source> {
    let s: Source = serde_yaml_ng::from_str(text).context("the model source")?;
    let item = manifest();
    ensure!(
        !s.nodes.is_empty() && s.nodes.len() <= item.nodes.len(),
        "{}: {} nodes; the manifest has {} ({})",
        s.name,
        s.nodes.len(),
        item.nodes.len(),
        item.node_names().join(", ")
    );
    for (i, (n, want)) in s.nodes.iter().zip(&item.nodes).enumerate() {
        ensure!(
            n.name == want.name && n.parent == want.parent,
            "{}: node {i} is {} (parent {:?}), want {} (parent {:?})",
            s.name,
            n.name,
            n.parent,
            want.name,
            want.parent
        );
    }
    for m in &s.markers {
        ensure!(
            s.node(&m.node).is_some(),
            "{}: marker {} on no node",
            s.name,
            m.name
        );
    }
    for (i, p) in s.parts.iter().enumerate() {
        if s.node(p.node()).is_none() {
            bail!(
                "{}: part {i} on node {:?}, which the source lacks",
                s.name,
                p.node()
            );
        }
        if region(p.region()).is_none() {
            bail!(
                "{}: part {i} in region {:?}, which the atlas lacks",
                s.name,
                p.region()
            );
        }
    }
    Ok(s)
}

impl Source {
    /// The built-in source of `style`.
    pub fn builtin(style: Style) -> anyhow::Result<Source> {
        let s = parse(text(style))?;
        ensure!(
            s.atlas == style.id(),
            "{}: atlas {:?}, want {:?}",
            s.name,
            s.atlas,
            style.id()
        );
        Ok(s)
    }

    /// A node's index by name.
    pub fn node(&self, name: &str) -> Option<usize> {
        self.nodes.iter().position(|n| n.name == name)
    }

    /// A marker's place in model space.
    pub fn marker(&self, name: &str) -> Option<[f32; 3]> {
        self.markers.iter().find(|m| m.name == name).map(|m| m.at)
    }
}
