use crate::{Inference, Kind, Settings, Source, disc, filter, model};
use anyhow::{Result, ensure};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use texture_pack::{Entry, Index, Selection, Texture, blob_path, level_bytes, pixel_hash, tag_key};

#[derive(Clone, Debug, Default, Serialize)]
pub struct Cost {
    pub images: u64,
    pub gpu_bytes: u64,
    pub rgba_bytes: u64,
    pub pixel_bytes: u64,
    pub stored_bytes: u64,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub maps: BTreeMap<String, Cost>,
    pub all: Cost,
    pub skipped: u64,
    pub refused: u64,
    pub reused: u64,
    pub written: u64,
    pub examples: Vec<String>,
    pub model_bytes: u64,
    pub additional_bytes: u64,
    pub seconds: [u64; 2],
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Progress {
    pub visited: u64,
    pub written: u64,
    pub refused: u64,
    pub reused: u64,
    pub map: String,
    pub tag: String,
}

impl Source {
    fn bc3(&self) -> bool {
        !self.cube && self.sprites.is_empty() && !matches!(self.kind, Kind::Normal | Kind::Mask)
    }
    fn network(&self, faces: &[Vec<u8>], settings: &Settings) -> bool {
        settings.network && filter::uses_model(self, faces)
    }
    // Changing the selected set, another tag's bytes or the map name
    // does not invalidate equal work. Bump the recipe for filter changes.
    fn key(&self, source: &str, scale: u32, network: bool) -> Result<String> {
        let recipe = serde_json::to_vec(&(
            1,
            source,
            self.width,
            self.height,
            self.kind,
            self.normal,
            self.wrap,
            &self.sprites,
            self.cube,
            scale,
            network.then_some(model::SHA),
        ))?;
        Ok(format!("{:x}", Sha256::digest(recipe)))
    }
    fn measure(&self, scale: u32) -> (u64, u64) {
        let (mut w, mut h) = (self.width * scale, self.height * scale);
        let faces = if self.cube { 6 } else { 1 };
        let (mut gpu, mut rgba) = (0, 0);
        loop {
            gpu += level_bytes(w, h, self.bc3()) as u64 * faces;
            rgba += u64::from(w) * u64::from(h) * 4 * faces;
            if w <= 1 && h <= 1 {
                return (gpu, rgba);
            }
            w = (w / 2).max(1);
            h = (h / 2).max(1);
        }
    }
}

fn compress(p: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity(level_bytes(w, h, true));
    for y in (0..h).step_by(4) {
        for x in (0..w).step_by(4) {
            let px = std::array::from_fn(|i| {
                let xx = (x + i as u32 % 4).min(w - 1);
                let yy = (y + i as u32 / 4).min(h - 1);
                let start = ((yy * w + xx) * 4) as usize;
                p[start..start + 4].try_into().unwrap()
            });
            out.extend(assets::encode::encode_block(gfx::dxt::BcKind::Bc3, &px));
        }
    }
    out
}

fn make(
    src: &Source,
    mut faces: Vec<Vec<u8>>,
    scale: u32,
    network: Option<&mut filter::Network<'_>>,
    stop: &dyn Fn() -> bool,
) -> Result<Texture> {
    if src.kind == Kind::Normal {
        for f in &mut faces {
            src.normal.unpack(f)
        }
    }
    let mut output = filter::process(src, &faces, scale, network)?;
    let (width, height) = (src.width * scale, src.height * scale);
    for chain in &mut output {
        for (mip, level) in chain.iter_mut().enumerate() {
            ensure!(!stop(), "Stopped");
            if src.kind == Kind::Normal {
                src.normal.pack(level)
            }
            if src.bc3() {
                *level = compress(level, (width >> mip).max(1), (height >> mip).max(1));
            }
        }
    }
    let result = Texture {
        width,
        height,
        bc3: src.bc3(),
        faces: output,
    };
    for (i, original) in faces.iter().enumerate() {
        let mut stored = result.rgba(i, 0)?;
        if src.kind == Kind::Normal {
            src.normal.unpack(&mut stored)
        }
        filter::check(src, original, &stored, scale)?;
    }
    Ok(result)
}

impl Report {
    fn refuse(&mut self, src: &Source, why: anyhow::Error) {
        self.refused += 1;
        if self.examples.len() < 20 {
            self.examples.push(format!(
                "{} / {} [{}]: {why:#}",
                src.map, src.tag, src.image
            ));
        }
    }
}

/// A scan reads one base image at a time for accurate deduplication. No
/// network request and no writes until the user actually chooses Build.
pub fn run(
    disc: &Path,
    data: &Path,
    settings: &Settings,
    build: bool,
    inference: &Inference<'_>,
    stop: impl Fn() -> bool,
    progress: impl FnMut(Progress),
) -> Result<Report> {
    run_watching(disc, data, settings, build, inference, stop, progress, |_, _| {})
}

/// Local events, never part of a socket reply. Borrow the first face for
/// a thumbnail while it is already decoded. The completed blob can be
/// previewed without installing a partial index.
pub enum Frame<'a> {
    Excluded,
    Waiting { hash: &'a str, rgba: &'a [u8] },
    Making,
    /// `bytes` is what was written for it now, none for one that was there.
    Ready { hash: &'a str, blob: &'a str, bytes: u64 },
    Refused,
}

pub fn run_watching(
    disc: &Path,
    data: &Path,
    settings: &Settings,
    build: bool,
    inference: &Inference<'_>,
    stop: impl Fn() -> bool,
    mut progress: impl FnMut(Progress),
    mut observe: impl FnMut(&Source, Frame<'_>),
) -> Result<Report> {
    settings.validate()?;
    let selection = Selection::read(data)?;
    let mut report = Report::default();
    let mut seen = BTreeSet::new();
    let mut maps = BTreeSet::new();
    let mut index = Index::default();
    let mut model = None;
    let mut estimated = [0f64; 2];
    let mut visited = 0;
    disc::scan(disc, |src, read| {
        ensure!(!stop(), "Stopped");
        visited += 1;
        progress(Progress {
            visited,
            map: src.map.clone(),
            tag: src.tag.clone(),
            written: report.written,
            reused: report.reused,
            refused: report.refused,
        });
        if selection.excluded.contains(&tag_key(&src.tag)) {
            observe(src, Frame::Excluded);
            report.skipped += 1;
            return Ok(());
        }
        if !settings.kinds.contains(&src.kind) {
            report.skipped += 1;
            return Ok(());
        }
        if build {
            observe(src, Frame::Making);
        }
        let scale = settings.scale;
        if src.width.max(src.height) > 8192 / scale
            || u64::from(src.width)
                * u64::from(src.height)
                * u64::from(scale * scale)
                * if src.cube { 6 } else { 1 }
                > 64 << 20
        {
            observe(src, Frame::Refused);
            report.refuse(src, anyhow::anyhow!("Picture too large"));
            return Ok(());
        }
        let faces = match read() {
            Ok(f) => f,
            Err(e) => {
                observe(src, Frame::Refused);
                report.refuse(src, e);
                return Ok(());
            }
        };
        let source = pixel_hash(&faces);
        if !build && let Some(rgba) = faces.first() {
            observe(src, Frame::Waiting { hash: &source, rgba });
        }
        let network = src.network(&faces, settings);
        let blob = src.key(&source, scale, network)?;
        let path = blob_path(data, &blob)?;
        let (gpu, rgba) = src.measure(scale);
        let fresh = !seen.contains(&blob);
        let cached = !fresh || (path.try_exists()? && Texture::read(data, &blob).is_ok());
        if cached {
            report.reused += 1;
        } else {
            // Reserve raw payload plus a conservative frame and metadata margin.
            report.additional_bytes += gpu + gpu / 100 + 4096;
            let pixels =
                u64::from(src.width) * u64::from(src.height) * if src.cube { 6 } else { 1 };
            let rates = if network {
                [500_000., 20_000.]
            } else {
                [2_000_000., 100_000.]
            };
            for i in 0..2 {
                estimated[i] += pixels as f64 * f64::from(scale * scale) / 4. / rates[i];
            }
            if network && !model::cached(data) {
                report.model_bytes = model::BYTES
            }
            if build {
                if network && model.is_none() {
                    model = Some(inference.load(data, &stop)?);
                }
                let mut failed = None;
                let mut run = |p: &[u8], w, h, s| {
                    let model = model.as_mut().expect("model loaded");
                    match model.run(p, w, h, s, &stop) {
                        Ok(result) => result,
                        Err(error) => {
                            failed = Some(error);
                            anyhow::bail!("The model process failed");
                        }
                    }
                };
                let filter = network.then_some(&mut run as &mut filter::Network<'_>);
                let output = make(src, faces, scale, filter, &stop);
                ensure!(!stop(), "Stopped");
                if let Some(error) = failed {
                    return Err(error);
                }
                match output {
                    Ok(t) => {
                        t.write(data, &blob)?;
                        report.written += 1;
                    }
                    Err(e) => {
                        observe(src, Frame::Refused);
                        report.refuse(src, e);
                        return Ok(());
                    }
                }
            }
        }
        let bytes = if build || cached {
            path.metadata().map_or(0, |m| m.len())
        } else {
            0
        };
        seen.insert(blob.clone());
        let local = maps.insert((src.map.clone(), blob.clone()));
        let cost = report.maps.entry(src.map.clone()).or_default();
        for (row, first) in [(cost, local), (&mut report.all, fresh)] {
            row.images += 1;
            row.gpu_bytes += gpu;
            row.rgba_bytes += rgba;
            if first {
                row.pixel_bytes += gpu;
                row.stored_bytes += bytes;
            }
        }
        if build {
            let bytes = if cached || !fresh { 0 } else { bytes };
            observe(src, Frame::Ready { hash: &source, blob: &blob, bytes });
        }
        index.insert(&src.map, &src.tag, src.image, Entry { source, blob });
        Ok(())
    })?;
    report.additional_bytes += report.model_bytes + report.all.images * 512;
    report.seconds = estimated.map(|v| v.ceil() as u64);
    if build {
        ensure!(!stop(), "Stopped");
        ensure!(
            !index.entries.is_empty(),
            "No pictures passed. The previous pack stays in place."
        );
        index.install(data)?;
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture() -> Source {
        Source {
            map: "a".into(),
            tag: "b".into(),
            image: 0,
            width: 4,
            height: 4,
            kind: Kind::Colour,
            normal: Default::default(),
            wrap: true,
            sprites: vec![],
            cube: false,
        }
    }
    #[test]
    fn only_inputs_that_affect_the_picture_change_its_key() -> Result<()> {
        let mut src = picture();
        let k = src.key("one", 2, false)?;
        src.map = "elsewhere".into();
        assert_eq!(k, src.key("one", 2, false)?);
        assert_ne!(k, src.key("two", 2, false)?);
        assert_ne!(k, src.key("one", 4, false)?);
        assert_ne!(k, src.key("one", 2, true)?);
        src.wrap = false;
        assert_ne!(k, src.key("one", 2, false)?);
        Ok(())
    }
    #[test]
    fn compressed_mips_include_the_two_short_blocks() -> Result<()> {
        let src = picture();
        let p = [100, 110, 120, 255].repeat(16);
        let t = make(&src, vec![p.clone()], 2, None, &|| false)?;
        assert_eq!(
            t.faces[0].iter().map(Vec::len).collect::<Vec<_>>(),
            [64, 16, 16, 16]
        );
        assert_eq!(src.measure(2), (112, 340));
        assert!(make(&src, vec![p], 2, None, &|| true).is_err());
        Ok(())
    }
}
