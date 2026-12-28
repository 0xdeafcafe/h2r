//! Real-ESRGAN general x4v3, SRVGGNetCompact. The pinned release stores
//! consecutive float32 OIHW, bias and PReLU tensors in a zip. No pickle VM.
use anyhow::{Context, Result, ensure};
use burn::tensor::{Tensor, TensorData, module, ops::ConvOptions};
use sha2::{Digest, Sha256};
use std::{
    io::{Cursor, Read},
    path::Path,
    time::Duration,
};

#[cfg(target_os = "macos")]
type DeviceBackend = burn::backend::Metal;
#[cfg(not(target_os = "macos"))]
type DeviceBackend = burn::backend::Wgpu;
type T<const D: usize> = Tensor<DeviceBackend, D>;

pub const SHA: &str = "8dc7edb9ac80ccdc30c3a5dca6616509367f05fbc184ad95b731f05bece96292";
pub const BYTES: u64 = 4_885_111;
const URL: &str =
    "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesr-general-x4v3.pth";
const FILE: &str = "realesr-general-x4v3.pth";
const TILE: usize = 192;
const HALO: usize = 34;

fn verify(bytes: &[u8]) -> Result<()> {
    ensure!(
        bytes.len() as u64 == BYTES && format!("{:x}", Sha256::digest(bytes)) == SHA,
        "Wrong model size or checksum. Remove {FILE} and try again."
    );
    Ok(())
}

fn weights(root: &Path) -> Result<Vec<u8>> {
    let path = root.join("models").join(FILE);
    if path.try_exists()? {
        let mut bytes = Vec::new();
        std::fs::File::open(path)?
            .take(BYTES + 1)
            .read_to_end(&mut bytes)?;
        verify(&bytes)?;
        return Ok(bytes);
    }
    // Constant public URL. No identifiers, telemetry or disc information.
    let mut bytes = Vec::new();
    ureq::AgentBuilder::new()
        .https_only(true)
        .timeout(Duration::from_secs(90))
        .build()
        .get(URL)
        .call()
        .context("Could not fetch the model. Choose Sharpen for offline use.")?
        .into_reader()
        .take(BYTES + 1)
        .read_to_end(&mut bytes)?;
    verify(&bytes)?;
    texture_pack::atomic(&path, &bytes)?;
    Ok(bytes)
}

struct Layer {
    kernel: T<4>,
    bias: T<1>,
    slope: Option<T<4>>,
}
pub struct Model(Vec<Layer>);

fn tensor<const D: usize>(
    zip: &mut zip::ZipArchive<Cursor<Vec<u8>>>,
    id: usize,
    shape: [usize; D],
) -> Result<T<D>> {
    let mut f = zip.by_name(&format!("archive/data/{id}"))?;
    ensure!(
        f.size() == 4 * shape.iter().product::<usize>() as u64,
        "Wrong shape for tensor {id}"
    );
    let mut data = Vec::new();
    f.read_to_end(&mut data)?;
    let v = data
        .chunks_exact(4)
        .map(|p| f32::from_le_bytes(p.try_into().unwrap()))
        .collect::<Vec<_>>();
    Ok(T::from_data(TensorData::new(v, shape), &Default::default()))
}

impl Model {
    pub fn load(root: &Path) -> Result<Self> {
        let mut zip = zip::ZipArchive::new(Cursor::new(weights(root)?))?;
        let mut layers = Vec::new();
        for i in 0..34 {
            let input = if i == 0 { 3 } else { 64 };
            let output = if i == 33 { 48 } else { 64 };
            layers.push(Layer {
                kernel: tensor(&mut zip, i * 3, [output, input, 3, 3])?,
                bias: tensor(&mut zip, i * 3 + 1, [output])?,
                slope: if i < 33 {
                    Some(tensor(&mut zip, i * 3 + 2, [1, 64, 1, 1])?)
                } else {
                    None
                },
            });
        }
        Ok(Self(layers))
    }

    fn forward(&self, mut x: T<4>) -> Result<Vec<f32>> {
        for l in &self.0 {
            x = module::conv2d(
                x,
                l.kernel.clone(),
                Some(l.bias.clone()),
                ConvOptions::new([1, 1], [1, 1], [1, 1], 1),
            );
            if let Some(s) = &l.slope {
                x = x.clone().clamp_min(0.) + x.clamp_max(0.) * s.clone();
            }
        }
        x.into_data()
            .into_vec::<f32>()
            .map_err(|e| anyhow::anyhow!("Reading the model result: {e:?}"))
    }

    /// The caller pads image edges. Overlap internal tile edges by the
    /// entire receptive radius, so no tile sees a neighbour as black.
    pub fn run(
        &self,
        rgba: &[u8],
        w: u32,
        h: u32,
        scale: u32,
        stop: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        let (w, h, s) = (w as usize, h as usize, scale as usize);
        ensure!(
            matches!(s, 2 | 4) && rgba.len() == w * h * 4,
            "Wrong model input"
        );
        let mut out = vec![255; w * h * 4 * s * s];
        for y in (0..h).step_by(TILE) {
            for x in (0..w).step_by(TILE) {
                ensure!(!stop(), "Stopped");
                let (x0, y0) = (x.saturating_sub(HALO), y.saturating_sub(HALO));
                let (tw, th) = ((x + TILE + HALO).min(w) - x0, (y + TILE + HALO).min(h) - y0);
                let mut input = vec![0f32; 3 * tw * th];
                for j in 0..th {
                    for i in 0..tw {
                        let p = ((j + y0) * w + i + x0) * 4;
                        for c in 0..3 {
                            input[c * tw * th + j * tw + i] = f32::from(rgba[p + c]) / 255.;
                        }
                    }
                }
                let residual = self.forward(T::from_data(
                    TensorData::new(input, [1, 3, th, tw]),
                    &Default::default(),
                ))?;
                for j in y..(y + TILE).min(h) {
                    for i in x..(x + TILE).min(w) {
                        let k = (j - y0) * tw + i - x0;
                        for v in 0..s {
                            for u in 0..s {
                                let dest = ((j * s + v) * w * s + i * s + u) * 4;
                                for c in 0..3 {
                                    let r = shuffle(&residual, tw * th, k, c, u, v, s);
                                    ensure!(r.is_finite(), "Invalid model output");
                                    out[dest + c] = (f32::from(rgba[(j * w + i) * 4 + c])
                                        + 255. * r)
                                        .round()
                                        .clamp(0., 255.)
                                        as u8;
                                }
                            }
                        }
                    }
                }
            }
        }
        Ok(out)
    }
}

// PixelShuffle(4) and a 2 by 2 area filter when the requested size is 2x.
fn shuffle(r: &[f32], plane: usize, k: usize, c: usize, u: usize, v: usize, s: usize) -> f32 {
    let n = 4 / s;
    let mut sum = 0.;
    for y in v * n..(v + 1) * n {
        for x in u * n..(u + 1) * n {
            sum += r[(16 * c + y * 4 + x) * plane + k];
        }
    }
    sum / (n * n) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shuffle_keeps_channels_and_averages_the_right_quadrant() {
        let r = (0..48).map(|i| i as f32).collect::<Vec<_>>();
        assert_eq!(shuffle(&r, 1, 0, 2, 3, 2, 4), 43.);
        assert_eq!(shuffle(&r, 1, 0, 1, 1, 0, 2), 20.5);
        assert!(verify(&[0; 16]).is_err());
    }
}

pub fn cached(root: &Path) -> bool {
    root.join("models")
        .join(FILE)
        .metadata()
        .is_ok_and(|m| m.len() == BYTES)
}
