//! Match announcer WAVs to the retail announcer mix (content/announcer/README.md).
//!
//! Usage: `content-gen announcer-mix RETAIL_DIR SOURCE_DIR OUT_DIR`
//! RETAIL_DIR holds retail lines exported from your own disc with `h2 sound`;
//! nothing from it is written to OUT_DIR but measured EQ and loudness.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use serde_json::Value;

const BANDS: [(&str, &str); 5] = [
    ("lo", "lowpass=f=200"),
    ("lm", "bandpass=f=450:width_type=h:w=500"),
    ("mid", "bandpass=f=2000:width_type=h:w=2000"),
    ("hm", "bandpass=f=4500:width_type=h:w=3000"),
    ("hi", "highpass=f=6000"),
];

/// Run a command and return its stderr (ffmpeg writes its measurements there).
fn exec(args: &[&str]) -> Result<String> {
    let r = Command::new(args[0])
        .args(&args[1..])
        .output()
        .with_context(|| format!("running {}", args[0]))?;
    Ok(String::from_utf8_lossy(&r.stderr).into_owned())
}

/// Mean volume of each band, relative to the `mid` band.
fn bands(f: &str) -> Result<Vec<(&'static str, f64)>> {
    let mut o: Vec<(&'static str, f64)> = Vec::new();
    for (n, flt) in BANDS {
        let r = exec(&[
            "ffmpeg", "-hide_banner", "-i", f, "-af", &format!("{flt},volumedetect"), "-f", "null", "-",
        ])?;
        let line = r
            .lines()
            .find(|l| l.contains("mean_volume"))
            .with_context(|| format!("no mean_volume for {f} ({n})"))?;
        let v: f64 = line
            .split(':')
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .with_context(|| format!("unreadable mean_volume line: {line}"))?
            .parse()?;
        o.push((n, v));
    }
    let mid = o.iter().find(|(k, _)| *k == "mid").map(|(_, v)| *v).unwrap();
    Ok(o.into_iter().map(|(k, v)| (k, v - mid)).collect())
}

fn get(b: &[(&'static str, f64)], k: &str) -> f64 {
    b.iter().find(|(n, _)| *n == k).map(|(_, v)| *v).unwrap()
}

fn loud(f: &str) -> Result<Value> {
    let s = exec(&[
        "ffmpeg", "-hide_banner", "-i", f, "-af", "loudnorm=print_format=json", "-f", "null", "-",
    ])?;
    let a = s.rfind('{').with_context(|| format!("no loudnorm output for {f}"))?;
    let b = s.rfind('}').with_context(|| format!("no loudnorm output for {f}"))?;
    Ok(serde_json::from_str(&s[a..=b])?)
}

fn input_i(v: &Value) -> Result<f64> {
    Ok(v["input_i"].as_str().context("loudnorm gave no input_i")?.parse()?)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 }
}

fn chain(g: &[(&str, f64); 4], vol: f64) -> String {
    [
        format!("lowshelf=f=200:g={:.1}", g[0].1),
        format!("equalizer=f=450:width_type=o:width=1.2:g={:.1}", g[1].1),
        format!("equalizer=f=4500:width_type=o:width=1.0:g={:.1}", g[2].1),
        format!("highshelf=f=6000:g={:.1}", g[3].1),
        "acompressor=threshold=-24dB:ratio=3:attack=5:release=80".to_string(),
        format!("volume={vol:.2}dB"),
        "alimiter=limit=0.94:attack=2:release=40:level=false".to_string(),
    ]
    .join(",")
}

/// Every `*.wav` under `dir` (recursive when asked), skipping dotfiles as glob does, sorted.
fn wavs(dir: &Path, recursive: bool, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            if recursive {
                wavs(&p, true, out);
            }
        } else if p.extension().is_some_and(|x| x == "wav") {
            out.push(p.to_string_lossy().into_owned());
        }
    }
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.len() < 3 {
        bail!("usage: content-gen announcer-mix RETAIL_DIR SOURCE_DIR OUT_DIR");
    }
    let mut retail = Vec::new();
    wavs(Path::new(&args[0]), true, &mut retail);
    retail.sort();
    if retail.is_empty() {
        bail!("no .wav files under {}", args[0]);
    }
    let mut rt = Vec::new();
    for f in &retail {
        rt.push(bands(f)?);
    }
    let t: Vec<(&str, f64)> = rt[0]
        .iter()
        .map(|(k, _)| (*k, median(rt.iter().map(|r| get(r, k)).collect())))
        .collect();
    let mut li = Vec::new();
    for f in &retail {
        li.push(input_i(&loud(f)?)?);
    }
    let ti = median(li);

    let (src, out) = (&args[1], &args[2]);
    std::fs::create_dir_all(out)?;
    let mut srcs = Vec::new();
    // Non-recursive: SOURCE_DIR/*.wav only.
    wavs(Path::new(src), false, &mut srcs);
    srcs.sort();
    for f in srcs {
        let name = Path::new(&f).file_name().unwrap().to_string_lossy().into_owned();
        let o = format!("{out}/{name}");
        let mut g: [(&str, f64); 4] = [("lo", 0.0), ("lm", 0.0), ("hm", 0.0), ("hi", 0.0)];
        let mut vol = 6.0;
        let mut b = Vec::new();
        for _ in 0..5 {
            exec(&[
                "ffmpeg", "-hide_banner", "-loglevel", "error", "-y", "-i", &f, "-af", &chain(&g, vol),
                "-ac", "1", "-ar", "44100", "-c:a", "pcm_s16le", &o,
            ])?;
            b = bands(&o)?;
            let i = input_i(&loud(&o)?)?;
            for (k, v) in g.iter_mut() {
                *v = (*v + (get(&t, k) - get(&b, k))).clamp(-20.0, 20.0);
            }
            vol += ti - i;
        }
        let l = loud(&o)?;
        let tilt: Vec<String> = g
            .iter()
            .map(|(k, _)| format!("{k}:{:+.1}", get(&b, k) - get(&t, k)))
            .collect();
        println!(
            "{name:<18} I={} TP={} tilt {}",
            l["input_i"].as_str().unwrap_or(""),
            l["input_tp"].as_str().unwrap_or(""),
            tilt.join(" ")
        );
    }
    let target: Vec<String> = t.iter().map(|(k, v)| format!("'{k}': {:?}", (v * 10.0).round() / 10.0)).collect();
    println!("target {{{}}} I {:?}", target.join(", "), ti);
    Ok(true)
}
