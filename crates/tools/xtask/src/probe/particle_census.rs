//! `cargo xtask probe particle-census [--repo DIR] [-v]`: how many particle
//! systems each static particle-walk refusal blocks, over every disc map's
//! prt3 tags (docs/engine/native-render/objects/native-particles.md,
//! "Walking a system's particles").
//!
//! Reads the tag repository `h2 tags extract` writes (default
//! `<data>/tags`, docs/formats/tags/tag-repo.md): each map's manifest names
//! its prt3 tags and their content; each tag file is decoded here. Reasons
//! are checked in the walk's order: the mirror's `orientation_<class>`, then
//! the host's `template_<name>`, then `particle_definition::definition`'s
//! first refusal as the baker reaches it (frame, rotation, alpha, size,
//! colour; in each the modifier, the argument, the range), by its name, with
//! `lacks_<input>` for `input_the_gpu_lacks_<input>`. Taken as on the sprite
//! path: the frame property is read unless the definition's fixed window
//! flag is set. The classes, templates and lanes are
//! `particle_mirror::check`, `native_particle_systems::TEMPLATES` and
//! `particle_definition`'s `INPUT_LANES` and `particle_system::HELD_INPUTS`;
//! keep them in step. Counts are (map, prt3) pairs, distinct paths and maps.
//! A drawn pair whose held input a baked curve covers only over 0..1 is drawn
//! on a frame its value is in 0..1 (`held_beyond_the_curve` otherwise);
//! those are counted under the table.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};

const DRAWN_CLASSES: [u16; 3] = [0, 1, 2];
const DRAWN_TEMPLATES: [&str; 7] = [
    "particle_alpha_blend",
    "particle_additive",
    "particle_alpha_multiply_add",
    "particle_alpha_test_no_lighting_fixed_for_glass",
    "particle_additive_tint",
    "particle_alpha_test_no_lighting",
    "particle_alpha_blend_tint",
];
/// `particle_definition::INPUT_LANES`.
const LANES: [i32; 7] = [0, 1, 2, 3, 11, 14, 15];
/// `particle_system::HELD_INPUTS`, the held lanes; of them those not in 0..1
/// by construction (`particle_definition::HELD_IN_UNIT` is 12 and 13).
const HELD: [i32; 9] = [4, 5, 6, 7, 8, 9, 10, 12, 13];
const HELD_LANES: usize = 4;
const HELD_IN_UNIT: [i32; 2] = [12, 13];

/// `tags::effects::function::FunctionType` bytes.
const IDENTITY: u8 = 0;
const CONSTANT: u8 = 1;
const TRANSITION: u8 = 2;
/// Multi linear key and multi spline; past 10 too.
const NOT_EVALUATED: [u8; 2] = [6, 8];
const FIXED_WINDOW: u32 = 0x10000;
const CALLBACK_INPUTS: u32 = 0xf80f;

fn u16_at(d: &[u8], at: usize) -> Result<u16> {
    let b = d.get(at..at + 2).with_context(|| format!("tag data ends before offset {at:#x}"))?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

fn i16_at(d: &[u8], at: usize) -> Result<i16> {
    Ok(u16_at(d, at)? as i16)
}

fn u32_at(d: &[u8], at: usize) -> Result<u32> {
    let b = d.get(at..at + 4).with_context(|| format!("tag data ends before offset {at:#x}"))?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// An H2TG file: its refs and the data, a block's address word the child's
/// offset in the data.
struct Tag {
    refs: Vec<String>,
    root: usize,
    data: Vec<u8>,
}

impl Tag {
    fn load(path: &std::path::Path) -> Result<Self> {
        let b = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        if b.get(..4) != Some(&b"H2TG"[..]) {
            bail!("{}: not a tag file", path.display());
        }
        let mut at = 16usize; // magic, version, kind, group, flags
        let u32n = |at: &mut usize| -> Result<u32> {
            let v = u32_at(&b, *at)?;
            *at += 4;
            Ok(v)
        };
        let mut strings = Vec::new();
        for _ in 0..u32n(&mut at)? {
            let n = u16_at(&b, at)? as usize;
            let s = b.get(at + 2..at + 2 + n).context("tag string table is cut short")?;
            strings.push(String::from_utf8_lossy(s).into_owned());
            at += 2 + n;
        }
        let mut refs = Vec::new();
        for _ in 0..u32n(&mut at)? {
            u32n(&mut at)?;
            let i = u32n(&mut at)? as usize;
            refs.push(strings.get(i).cloned().context("tag ref names a missing string")?);
        }
        let n = u32n(&mut at)? as usize; // raws
        at += 44 * n;
        let n = u32n(&mut at)? as usize; // losses
        at += 4 * n;
        let n = u32n(&mut at)? as usize; // nodes: node 0 is the root
        let root = if n > 0 { u32_at(&b, at)? as usize } else { 0 };
        at += 24 * n;
        let n = u32n(&mut at)? as usize; // fixups
        at += 12 * n;
        let n = u32n(&mut at)? as usize;
        let data = b.get(at..at + n).context("tag data is cut short")?.to_vec();
        Ok(Self { refs, root, data })
    }

    fn reference(&self, off: usize) -> Result<Option<&String>> {
        let i = u32_at(&self.data, off + 4)? as usize;
        Ok(self.refs.get(i))
    }

    /// A property's function blob: (kind, flags), `None` with no data.
    fn function(&self, at: usize) -> Result<Option<(u8, u8)>> {
        let n = u32_at(&self.data, at + 8)?;
        let addr = u32_at(&self.data, at + 12)? as usize;
        if n < 4 {
            return Ok(None);
        }
        let b = self.data.get(addr..addr + 2).context("function blob is outside the tag data")?;
        Ok(Some((b[0], b[1])))
    }
}

/// `particle_definition::definition`'s refusal, by its name, or `None`, and
/// whether a held lane is bounded (`Held::bounded`).
fn baked(t: &Tag) -> Result<(Option<String>, bool)> {
    let r = t.root;
    let flags = u32_at(&t.data, r)?;
    let mask = u32_at(&t.data, r + 0x98)? & CALLBACK_INPUTS;
    let mut held: Vec<i32> = Vec::new();
    let mut bounded = false;

    let mut lane = |i: i32, argument: bool, holds: bool| -> Option<String> {
        if HELD.contains(&i) {
            if !held.contains(&i) {
                if held.len() == HELD_LANES {
                    return Some("held_lanes".to_string());
                }
                held.push(i);
            }
            if argument && !holds && !HELD_IN_UNIT.contains(&i) {
                bounded = true;
            }
            return None;
        }
        if !LANES.contains(&i) {
            return Some(format!("lacks_{i}"));
        }
        if mask & (1u32 << i) == 0 {
            return Some("input_outside_the_mask".to_string());
        }
        if i == 1 && argument && !holds {
            return Some("age_beyond_the_curve".to_string());
        }
        None
    };

    let mut order: Vec<(usize, &str)> = Vec::new();
    if flags & FIXED_WINDOW == 0 {
        order.push((0x5c, "frame"));
    }
    order.extend([(0x4c, "rotation"), (0x2c, "alpha"), (0x3c, "size"), (0x1c, "colour")]);
    for (off, slot) in order {
        let at = r + off;
        let i = i16_at(&t.data, at)? as i32;
        let rg = i16_at(&t.data, at + 2)? as i32;
        let modifier = i16_at(&t.data, at + 4)?;
        let mi = i16_at(&t.data, at + 6)? as i32;
        let Some((kind, fflags)) = t.function(at)? else {
            return Ok((Some("no_function".to_string()), false));
        };
        let ranged = fflags & 1 != 0;
        if slot == "colour" {
            let stops = fflags >> 4;
            if (kind == CONSTANT && (!ranged || stops <= 1)) || stops == 1 || stops >= 5 {
                continue;
            }
        }
        if mi >= 0 && (modifier == 1 || modifier == 2) {
            if let Some(x) = lane(mi, false, true) {
                return Ok((Some(x), false));
            }
        }
        if kind != CONSTANT && kind != 6 && kind != 8 && kind <= 10 {
            if let Some(x) = lane(i, true, kind == IDENTITY || kind == TRANSITION) {
                return Ok((Some(x), false));
            }
        }
        if ranged && !NOT_EVALUATED.contains(&kind) && kind <= 10 {
            if let Some(x) = lane(rg, false, true) {
                return Ok((Some(x), false));
            }
        }
    }
    Ok((None, bounded))
}

fn reasons(t: &Tag) -> Result<(Vec<String>, bool)> {
    let r = t.root;
    let cls = u16_at(&t.data, r + 4)?;
    let template = t.reference(r + 0xc)?;
    let name = match template {
        Some(s) => s.rsplit('\\').next().unwrap_or("").to_lowercase(),
        None => "unnamed".to_string(),
    };
    let mut out = Vec::new();
    if !DRAWN_CLASSES.contains(&cls) {
        out.push(format!("orientation_{cls}"));
    }
    if !DRAWN_TEMPLATES.contains(&name.as_str()) {
        out.push(format!("template_{name}"));
    }
    let (b, bounded) = baked(t)?;
    if let Some(b) = b {
        out.push(b);
    }
    Ok((out, bounded))
}

fn default_repo() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    home.join("Library/Application Support/h2recomp/data/tags")
}

const USAGE: &str = "usage: cargo xtask probe particle-census [--repo DIR] [-v]
  --repo DIR   the tag repository `h2 tags extract` writes (default <data>/tags)
  -v           each prt3 path and its reasons
";

pub fn run(args: &[String]) -> Result<bool> {
    let mut repo = default_repo();
    let mut verbose = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return Ok(true);
            }
            "-v" => verbose = true,
            "--repo" => repo = PathBuf::from(it.next().context("--repo needs a directory")?),
            other => {
                if let Some(v) = other.strip_prefix("--repo=") {
                    repo = PathBuf::from(v);
                } else {
                    bail!("unknown argument {other}\n\n{USAGE}");
                }
            }
        }
    }

    let mut cache: HashMap<(String, String), (Vec<String>, bool)> = HashMap::new();
    let mut paths: BTreeMap<String, Vec<String>> = BTreeMap::new();
    // First-reason counts in first-seen order, so ties print as Python's
    // `Counter.most_common` did.
    let mut first_order: Vec<String> = Vec::new();
    let mut first: HashMap<String, usize> = HashMap::new();
    let mut maps: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut pairs = 0usize;
    let mut checked = 0usize;
    let mut checked_paths: BTreeSet<String> = BTreeSet::new();

    let maps_dir = repo.join("maps");
    let mut manifests: Vec<PathBuf> = std::fs::read_dir(&maps_dir)
        .with_context(|| format!("reading {}", maps_dir.display()))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "txt"))
        .collect();
    manifests.sort();
    for manifest in manifests {
        let mname = manifest.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let text = std::fs::read_to_string(&manifest).with_context(|| format!("reading {}", manifest.display()))?;
        for line in text.lines() {
            let f: Vec<&str> = line.split('\t').collect();
            if f.len() < 4 || f[0] != "tag" || f[1] != "prt3" {
                continue;
            }
            let path = f[2].replace("\\\\", "\\");
            let key = (path.clone(), f[3].to_string());
            if !cache.contains_key(&key) {
                let base = format!("{}.prt3", repo.join("tags").join(path.replace('\\', "/")).display());
                let variant = PathBuf::from(format!("{base}~{}", f[3]));
                let file = if variant.exists() { variant } else { PathBuf::from(&base) };
                cache.insert(key.clone(), reasons(&Tag::load(&file)?)?);
            }
            let (out, bounded) = cache[&key].clone();
            if bounded && out.is_empty() {
                checked += 1;
                checked_paths.insert(path.clone());
            }
            let k = out.first().cloned().unwrap_or_else(|| "drawn".to_string());
            paths.insert(path, out);
            pairs += 1;
            if !first.contains_key(&k) {
                first_order.push(k.clone());
            }
            *first.entry(k.clone()).or_insert(0) += 1;
            maps.entry(k).or_default().insert(mname.clone());
        }
    }

    let mut by_path: HashMap<String, usize> = HashMap::new();
    for o in paths.values() {
        let k = o.first().cloned().unwrap_or_else(|| "drawn".to_string());
        *by_path.entry(k).or_insert(0) += 1;
    }
    println!("{pairs} (map, prt3) pairs, {} distinct paths", paths.len());
    println!("{:<48} {:>6} {:>6} {:>5}", "first reason", "pairs", "paths", "maps");
    let mut rows: Vec<(&String, usize)> = first_order.iter().map(|k| (k, first[k])).collect();
    rows.sort_by_key(|a| std::cmp::Reverse(a.1)); // stable: ties keep first-seen order
    for (k, n) in rows {
        let p = by_path.get(k).copied().unwrap_or(0);
        let m = maps.get(k).map_or(0, |s| s.len());
        println!("{:<48} {:>6} {:>6} {:>5}", k, n, p, m);
    }
    println!(
        "drawn with a held input checked against 0..1 each frame: {checked} pairs, {} paths",
        checked_paths.len()
    );
    if verbose {
        for (p, o) in &paths {
            let reasons = if o.is_empty() { "drawn".to_string() } else { o.join(" ") };
            println!("{p} {reasons}");
        }
    }
    Ok(true)
}
