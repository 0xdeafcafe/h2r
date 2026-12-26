//! A `snd!` as a WAV per pitch range and permutation
//! (`<stem>.r<range>.p<permutation>.<name>.wav`, without the name when the
//! map has none), FLAC beside each when asked, and
//! `<stem>.sound.json`: the header and each permutation's file, name, rate,
//! channels, length, gain and skip fraction. Decoded by the audition's
//! decoder (`App::sound_info`, `App::sound_clip`), the one the Wave tab
//! plays.
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Item, Options, Out, file_safe, wav, with_suffix};
use crate::app::App;
use crate::app::audition::PermInfo;

/// A permutation's file stem: `<stem>.r<range>.p<permutation>`, then
/// `.<name>` when it has one. The numbers come first and keep two of one
/// name apart.
fn stem(base: &Path, range: usize, permutation: usize, info: &PermInfo) -> PathBuf {
    let name = info.name.as_deref().map(|n| format!(".{}", file_safe(&n.replace(['/', '\\'], "_"))));
    with_suffix(base, &format!(".r{range}.p{permutation}{}", name.unwrap_or_default()))
}

pub(super) fn plan(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let info = app.sound_info(item.tag).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for (r, range) in info.ranges.iter().enumerate() {
        for (p, perm) in range.iter().enumerate() {
            let s = stem(base, r, p, perm);
            files.push(with_suffix(&s, ".wav"));
            if o.flac {
                files.push(with_suffix(&s, ".flac"));
            }
        }
    }
    if o.sound_json {
        files.push(with_suffix(base, ".sound.json"));
    }
    let notes = if info.ranges.iter().all(Vec::is_empty) { vec!["the sound has no permutations".into()] } else { Vec::new() };
    Ok((files, notes))
}

pub(super) fn write(app: &mut App, item: &Item, base: &Path, o: &Options) -> Result<Vec<Out>, String> {
    let info = app.sound_info(item.tag).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut rows = Vec::new();
    for (r, range) in info.ranges.iter().enumerate() {
        for (p, perm) in range.iter().enumerate() {
            let s = stem(base, r, p, perm);
            match app.sound_clip(item.tag, r, p) {
                Ok(clip) => {
                    let wav_path = with_suffix(&s, ".wav");
                    out.push(Out::File(wav_path.clone(), wav::wav(&clip.pcm, clip.channels, clip.rate)));
                    let flac_path = o.flac.then(|| with_suffix(&s, ".flac"));
                    if let Some(f) = &flac_path {
                        out.push(Out::File(f.clone(), wav::flac(&clip.pcm, clip.channels, clip.rate)));
                    }
                    rows.push(json!({
                        "range": r, "permutation": p,
                        "range_name": info.range_names[r], "name": perm.name,
                        "wav": file_name(&wav_path), "flac": flac_path.as_deref().map(file_name),
                        "rate": clip.rate, "channels": clip.channels, "frames": clip.frames(),
                        "duration_ms": clip.duration_ms(), "gain_db": perm.gain_db, "skip_fraction": perm.skip_fraction,
                    }));
                }
                Err(e) => {
                    out.push(Out::Note(format!("range {r} permutation {p}: {e}")));
                    rows.push(json!({"range": r, "permutation": p, "name": perm.name, "error": e.to_string()}));
                }
            }
        }
    }
    if rows.iter().all(|r| r.get("error").is_some()) && !rows.is_empty() {
        return Err(rows[0]["error"].as_str().unwrap_or("not decoded").to_owned());
    }
    if o.sound_json {
        let doc = json!({
            "tag": item.id,
            "sample_rate": info.sample_rate,
            "encoding": info.encoding,
            "compression": info.compression,
            "max_play_time_ms": info.max_play_time_ms,
            "flags": info.flags,
            "class": info.class,
            "class_name": ::workspace::import::class_name(info.class),
            "playback": info.playback.map(|b| json!({
                "gain_db": b.gain_db, "gain_range_db": b.gain_range_db,
                "pitch_cents": b.pitch_cents, "distance": b.distance,
            })),
            "permutations": rows,
        });
        let text = serde_json::to_vec_pretty(&doc).map_err(|e| e.to_string())?;
        out.push(Out::File(with_suffix(base, ".sound.json"), text));
    }
    Ok(out)
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}
