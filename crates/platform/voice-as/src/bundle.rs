//! The two networks in one file: what is needed of the publisher's two, with
//! each weight that is kept as a direction and a length made one.
use std::{collections::HashMap, path::Path};

use anyhow::{Context, Result, bail, ensure};
use safetensors::{Dtype, tensor::TensorView};

use crate::{hear, torch::Weights};

/// `g` times `v` over the length of `v`, for each slice of `v` that has a
/// length of its own (`torch.nn.utils.weight_norm`).
fn one(shape: &[usize], v: &[f32], by: &[usize], g: &[f32]) -> Result<Vec<f32>> {
    let [a, b, c] = shape[..] else {
        bail!("expected a kernel, got {shape:?}")
    };
    // Every slice is what shares an index on one side: the first or the last.
    let last = by == [1, 1, c] && c > 1;
    ensure!(last || by == [a, 1, 1], "{by:?} lengths for {shape:?}");
    let slice = |i: usize| if last { i % c } else { i / (b * c) };
    let mut long = vec![0.0_f64; g.len()];
    for (i, x) in v.iter().enumerate() {
        long[slice(i)] += f64::from(*x).powi(2);
    }
    let whole = v.iter().enumerate().map(|(i, x)| {
        let s = slice(i);
        (f64::from(*x) * f64::from(g[s]) / long[s].sqrt()) as f32
    });
    Ok(whole.collect())
}

/// Whether the part of WavLM that is used needs it.
fn heard(name: &str) -> bool {
    match name.strip_prefix("encoder.layers.") {
        Some(rest) => rest
            .split_once('.')
            .and_then(|(n, _)| n.parse().ok())
            .is_some_and(|n: usize| n < hear::LAYERS),
        None => {
            name != "mask_emb"
                && name != "encoder.layer_norm.weight"
                && name != "encoder.layer_norm.bias"
        }
    }
}

/// Reads the publisher's two files and writes `out`. It tells how many
/// tensors are in it.
pub fn make(wavlm: &Path, hifigan: &Path, out: &Path) -> Result<usize> {
    let mut all = All::new();
    for (path, under, to) in [(wavlm, "model.", "hear."), (hifigan, "generator.", "say.")] {
        let mut file = Weights::open(path)?;
        let names: Vec<String> = file.names().map(String::from).collect();
        for name in &names {
            let Some(short) = name.strip_prefix(under) else {
                continue;
            };
            if (to == "hear." && !heard(short)) || short.ends_with(".weight_g") {
                continue;
            }
            let (shape, mut v) = file.read(name)?;
            let mut short = short.to_string();
            if let Some(p) = short.strip_suffix("_v").map(String::from) {
                let long = name.strip_suffix("_v").unwrap_or(name);
                let (by, g) = file.read(&format!("{long}_g"))?;
                v = one(&shape, &v, &by, &g).with_context(|| name.clone())?;
                short = p;
            }
            ensure!(v.iter().all(|x| x.is_finite()), "{name} is not all numbers");
            let bytes = v.iter().flat_map(|x| x.to_le_bytes()).collect();
            all.insert(format!("{to}{short}"), (shape, bytes));
        }
    }
    let about = "kNN-VC v0.1: HiFi-GAN (MIT) and WavLM-Large to layer 6 (CC-BY-SA-3.0)";
    write(all, about, out)
}

/// Each tensor's shape and its bytes.
type All = HashMap<String, (Vec<usize>, Vec<u8>)>;

fn write(all: All, about: &str, out: &Path) -> Result<usize> {
    let views = all
        .iter()
        .map(|(k, (shape, bytes))| Ok((k, TensorView::new(Dtype::F32, shape.clone(), bytes)?)))
        .collect::<Result<Vec<_>>>()?;
    let about = HashMap::from([("about".to_string(), about.to_string())]);
    safetensors::serialize_to_file(views, Some(about), out)?;
    Ok(all.len())
}

/// Copies the tensors of `path` that begin with `under` and that `keep`
/// names, with `to` in its place.
fn copy(all: &mut All, path: &Path, under: &str, to: &str, keep: fn(&str) -> bool) -> Result<()> {
    let mut file = Weights::open(path)?;
    let names: Vec<String> = file.names().map(String::from).collect();
    for name in &names {
        let Some(short) = name.strip_prefix(under).filter(|s| keep(s)) else {
            continue;
        };
        let (shape, v) = file.read(name)?;
        ensure!(v.iter().all(|x| x.is_finite()), "{name} is not all numbers");
        let bytes = v.iter().flat_map(|x| x.to_le_bytes()).collect();
        all.insert(format!("{to}{short}"), (shape, bytes));
    }
    Ok(())
}

/// What listens in [`crate::act`]: ContentVec and RMVPE, as RVC publishes them.
pub fn ears(content: &Path, pitch: &Path, out: &Path) -> Result<usize> {
    let mut all = All::new();
    copy(&mut all, content, "model.", "content.", |name| {
        let layer = name.strip_prefix("encoder.layers.");
        let layer = layer.and_then(|r| r.split('.').next()?.parse::<usize>().ok());
        match layer {
            Some(n) => n < 12,
            None => [
                "feature_extractor.",
                "layer_norm.",
                "post_extract_proj.",
                "encoder.pos_conv.",
                "encoder.layer_norm.",
            ]
            .iter()
            .any(|p| name.starts_with(p)),
        }
    })?;
    // The one weight whose lengths belong to its last side.
    let name = "content.encoder.pos_conv.0.weight";
    let floats = |all: &mut All, key: &str| -> Result<(Vec<usize>, Vec<f32>)> {
        let (shape, b) = all.remove(key).with_context(|| format!("no {key}"))?;
        let four = b.chunks_exact(4);
        Ok((
            shape,
            four.map(|x| f32::from_le_bytes([x[0], x[1], x[2], x[3]]))
                .collect(),
        ))
    };
    let (shape, v) = floats(&mut all, &format!("{name}_v"))?;
    let (by, g) = floats(&mut all, &format!("{name}_g"))?;
    let v = one(&shape, &v, &by, &g)?;
    all.insert(
        name.into(),
        (shape, v.iter().flat_map(|x| x.to_le_bytes()).collect()),
    );
    // How many batches it was taught on is kept beside the weights, and is
    // too large for the 16 bits it is kept in.
    copy(&mut all, pitch, "", "pitch.", |name| {
        !name.ends_with(".num_batches_tracked")
    })?;
    write(
        all,
        "ContentVec (MIT) to layer 12, and RMVPE as RVC publishes it (MIT)",
        out,
    )
}

/// A voice to begin teaching from, and what it is taught against.
pub fn base(voice: &Path, against: &Path, out: &Path) -> Result<usize> {
    let mut all = All::new();
    copy(&mut all, voice, "model.", "voice.", |_| true)?;
    copy(&mut all, against, "model.", "against.", |_| true)?;
    write(
        all,
        "RVC v2, 32 kHz with pitch: f0G32k and f0D32k (MIT)",
        out,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_belongs_to_each_first_or_each_last() {
        let v = [3., 4., 0., 5.];
        let first = one(&[2, 1, 2], &v, &[2, 1, 1], &[10., 1.]).unwrap();
        assert_eq!(first, [6., 8., 0., 1.]);
        let v = [3., 1., 4., 0.];
        let last = one(&[2, 1, 2], &v, &[1, 1, 2], &[10., 2.]).unwrap();
        assert_eq!(last, [6., 2., 8., 0.]);
        assert!(one(&[2, 1, 2], &v, &[1, 1, 1], &[1.]).is_err());
    }

    #[test]
    fn only_what_is_heard_with_is_kept() {
        assert!(heard("encoder.layers.5.fc1.weight"));
        assert!(!heard("encoder.layers.6.fc1.weight"));
        assert!(!heard("encoder.layers.12.fc1.weight"));
        assert!(heard("encoder.pos_conv.0.weight_v"));
        assert!(!heard("mask_emb"));
    }
}
