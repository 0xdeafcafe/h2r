//! `h2 playspace grounds`: every material a ground can be made of
//! (`ground_edit::materials`), read from the level that has it: how large its
//! pictures lie there, and the square of it the game draws
//! (docs/apps/studio/ground.md, "What it is made of").

use std::collections::HashMap;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use assets::{Region, ResourceFiles};
use blockout_build::ground::{self, Found, Laid, Picture};
use editor_core::MapSource;
use ground_edit::materials::{SOURCES, Source};
use map::ResourceFile;
use scenario_edit::geometry::SHARED_CACHES;

/// The most texels a side a written picture has: enough to judge it by.
const SHOWN: u32 = 512;

/// Reads sections out of the level's file and the shared ones.
struct Raw<'a>(&'a mut ResourceFiles);

impl tags::geometry::RawSource for Raw<'_> {
    fn read_raw(&mut self, pointer: map::RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        let read = self.0.read(pointer.file, pointer.offset, size);
        read.map_err(|_| tags::Error::MissingResource(pointer.file))
    }
}

pub(super) fn run(args: Vec<String>) -> Result<()> {
    let (mut wanted, mut out, mut disc) = (Vec::new(), None, None);
    let mut args = args.into_iter();
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => super::playspace_cmd::HELP.exit(),
            "--out" => out = Some(PathBuf::from(args.next().context("--out needs DIR")?)),
            "--disc" => disc = Some(PathBuf::from(args.next().context("--disc needs ISO")?)),
            s if s.starts_with('-') => return Err(super::playspace_cmd::HELP.unknown(s)),
            _ => wanted.push(a),
        }
    }
    if let Some(dir) = &out {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    let disc = disc.map(Ok).unwrap_or_else(super::default_disc)?;
    let source = MapSource::open(&disc)?;
    let mut known: HashMap<&str, Arc<Laid>> = HashMap::new();
    let mut failed = 0;
    println!("{:<24} {:<6} {:>16}  {}", "material", "kind", "one turn, units", "each picture, units a repeat");
    for s in
        SOURCES.iter().filter(|s| wanted.is_empty() || wanted.iter().any(|w| s.id.contains(w.as_str()) || s.map == w))
    {
        if let Err(e) = one(&source, s, out.as_deref(), &mut known) {
            failed += 1;
            println!("{:<24} {e:#}", s.id);
        }
    }
    anyhow::ensure!(failed == 0, "{failed} of the materials do not read");
    Ok(())
}

fn one<'a>(disc: &MapSource, s: &'a Source, out: Option<&Path>, known: &mut HashMap<&'a str, Arc<Laid>>) -> Result<()> {
    let mut files = ResourceFiles::new();
    for (file, name) in [(ResourceFile::Local, s.map)].into_iter().chain(SHARED_CACHES) {
        // A folder of maps may have no shared ones.
        let Ok((path, region)) = disc.location(name) else { continue };
        let (base, length) = match region {
            Some(region) => region,
            None => (0, std::fs::metadata(&path)?.len()),
        };
        files.set(file, Region { path, base, length })?;
    }
    let mut map = disc.open_map(s.map)?;
    let found = Found::open(&mut map, s)?;
    let laid = match known.get(s.shader) {
        Some(laid) => Arc::clone(laid),
        None => {
            let laid = ground::laid(&mut map, &mut Raw(&mut files), found.shader)?;
            let laid = Arc::new(laid.ok_or_else(|| anyhow!("no face of {} is drawn with it", s.map))?);
            known.insert(s.shader, Arc::clone(&laid));
            laid
        }
    };
    let sizes: Vec<String> = std::iter::once(&found.mix.base)
        .chain(&found.mix.pictures)
        .chain(&found.mix.over)
        .map(|l| laid.repeat(l.times))
        .map(|[u, v]| if (u - v).abs() < 0.05 * u { format!("{u:.1}") } else { format!("{u:.1}x{v:.1}") })
        .collect();
    let turn = format!("{:.1} x {:.1}", laid.span[0], laid.span[1]);
    println!("{:<24} {:<6} {turn:>16}  {}", s.id, s.kind.words(), sizes.join(", "));
    let Some(dir) = out else { return Ok(()) };
    let mut decode = |id| {
        let image = tags::Image::read(&mut map, id, 0).ok()?;
        let level =
            assets::decode_image(&image, &mut files).ok()?.levels.into_iter().find(|l| l.level == 0 && l.face == 0)?;
        Some(Picture { width: level.width, height: level.height, rgba: level.rgba })
    };
    let tile = found.tile(&laid, &mut decode).ok_or_else(|| anyhow!("a picture of it does not read"))?;
    write(&dir.join(format!("{}.png", s.id)), &smaller(tile))
}

/// `p` halved until it is no larger than it needs to be to judge.
fn smaller(mut p: Picture) -> Picture {
    while p.width > SHOWN {
        let (w, h) = (p.width / 2, p.height / 2);
        let at = |x: u32, y: u32, k: u32| u32::from(p.rgba[((y * p.width + x) * 4 + k) as usize]);
        let of = |i: u32| {
            let (x, y, k) = (i / 4 % w * 2, i / 4 / w * 2, i % 4);
            ((at(x, y, k) + at(x + 1, y, k) + at(x, y + 1, k) + at(x + 1, y + 1, k) + 2) / 4) as u8
        };
        let rgba = (0..w * h * 4).map(of).collect();
        p = Picture { width: w, height: h, rgba };
    }
    p
}

fn write(path: &Path, p: &Picture) -> Result<()> {
    let file = std::fs::File::create(path).with_context(|| format!("write {}", path.display()))?;
    let mut encoder = png::Encoder::new(BufWriter::new(file), p.width, p.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&p.rgba)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_halved_by_its_mean() {
        let p = Picture {
            width: 1024,
            height: 1024,
            rgba: [[0, 100, 200, 255], [100, 100, 0, 255]].concat().repeat(1024 * 512),
        };
        let s = smaller(p);
        assert_eq!((s.width, s.height), (512, 512));
        assert!(s.rgba.chunks_exact(4).all(|c| c == [50, 100, 100, 255]));
    }
}
