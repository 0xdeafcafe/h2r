//! Motion capture, from a video file to a clip that is there when it is
//! opened again. The video is of a figure that is drawn here: nobody was
//! filmed, and nothing of it is from the disc.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, ensure};
use dear_imgui_rs::Key;
use serde_json::json;

use super::{Run, Walk, walk, walk_bare};
use crate::app::mocap::{Act, Step as Part};

const SIZE: [u32; 2] = [480, 640];
const FPS: u32 = 30;
const FRAMES: u32 = 90;
const NAME: &str = "walkproof_wave";
const PACKAGE: &str = "scratch";
const LEVEL: &str = "lockout";

type Point = [f32; 2];

/// One limb of the figure: its two ends in heads from the hips, how thick it
/// is at each, and its colour.
type Limb = (Point, Point, [f32; 2], [u8; 3]);

const SKIN: [u8; 3] = [214, 164, 132];
const SHIRT: [u8; 3] = [52, 92, 156];
const LEGS: [u8; 3] = [58, 60, 74];
const SHOES: [u8; 3] = [28, 26, 26];
const WALL: [u8; 3] = [196, 198, 200];
const FLOOR: [u8; 3] = [138, 122, 104];

/// The figure at `time`: it stands, waves its right hand, and stands again.
fn limbs(time: f32) -> Vec<Limb> {
    // Nothing moves in the first half second and the last.
    let on = ((time - 0.5) * 3.0).clamp(0.0, 1.0) * ((2.5 - time) * 3.0).clamp(0.0, 1.0);
    let wave = (time * 9.0).sin() * 0.35 * on;
    let mix = |a: Point, b: Point| [a[0] + (b[0] - a[0]) * on, a[1] + (b[1] - a[1]) * on];
    // Up is less, as in a picture. Its right is at the left.
    let (elbow, hand) = (mix([-1.05, -1.15], [-1.5, -2.2]), mix([-1.1, 0.0], [-1.35 + wave, -3.3]));
    vec![
        ([-0.35, 0.0], [-0.42, 1.75], [0.42, 0.3], LEGS),
        ([-0.42, 1.75], [-0.44, 3.4], [0.28, 0.2], LEGS),
        ([0.35, 0.0], [0.42, 1.75], [0.42, 0.3], LEGS),
        ([0.42, 1.75], [0.44, 3.4], [0.28, 0.2], LEGS),
        ([-0.44, 3.5], [-0.62, 3.6], [0.2, 0.16], SHOES),
        ([0.44, 3.5], [0.62, 3.6], [0.2, 0.16], SHOES),
        ([0.0, -0.1], [0.0, -2.0], [0.62, 0.78], SHIRT),
        ([0.8, -2.25], [1.05, -1.15], [0.27, 0.22], SHIRT),
        ([1.05, -1.15], [1.1, 0.0], [0.2, 0.15], SKIN),
        ([1.1, 0.0], [1.1, 0.2], [0.17, 0.14], SKIN),
        ([-0.8, -2.25], elbow, [0.27, 0.22], SHIRT),
        (elbow, hand, [0.2, 0.15], SKIN),
        (hand, [hand[0], hand[1] - 0.2], [0.17, 0.14], SKIN),
        ([0.0, -2.4], [0.0, -2.9], [0.2, 0.2], SKIN),
        ([0.0, -3.2], [0.0, -3.45], [0.4, 0.42], SKIN),
        ([0.0, -3.66], [0.0, -3.7], [0.41, 0.36], SHOES),
    ]
}

/// The picture at `time`, RGB.
fn picture(time: f32) -> Vec<u8> {
    let [w, h] = SIZE;
    let head = h as f32 / 9.5;
    let (middle, hips) = (w as f32 * 0.5, h as f32 * 0.52);
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    let limbs = limbs(time);
    for y in 0..h {
        for x in 0..w {
            let p = [(x as f32 - middle) / head, (y as f32 - hips) / head];
            let mut ink = if p[1] > 3.3 { FLOOR } else { WALL };
            for (a, b, [thick, thin], colour) in &limbs {
                let along = [b[0] - a[0], b[1] - a[1]];
                let long = (along[0] * along[0] + along[1] * along[1]).max(1e-6);
                let share = (((p[0] - a[0]) * along[0] + (p[1] - a[1]) * along[1]) / long).clamp(0.0, 1.0);
                let off = [p[0] - a[0] - along[0] * share, p[1] - a[1] - along[1] * share];
                let wide = thick + (thin - thick) * share;
                let far = (off[0] * off[0] + off[1] * off[1]).sqrt() / wide;
                if far < 1.0 {
                    // Lit from the left, as a round limb is.
                    let lit = 1.0 - 0.35 * (off[0] / wide * 0.6 + far * 0.4).clamp(0.0, 1.0);
                    ink = colour.map(|c| (f32::from(c) * lit) as u8);
                }
            }
            out.extend(ink);
        }
    }
    out
}

/// An atom of a movie: how long it is, its kind and what is in it.
fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let long = 8 + parts.iter().map(|p| p.len()).sum::<usize>();
    let mut out = (long as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    parts.iter().for_each(|p| out.extend_from_slice(p));
    out
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// A QuickTime movie of JPEG pictures, [`FPS`] a second.
fn movie(pictures: &[Vec<u8>], [w, h]: [u32; 2]) -> Vec<u8> {
    const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];
    let count = pictures.len() as u32;
    let start = atom(b"ftyp", &[b"qt  ", &words(&[0x2005_0300]), b"qt  "]);
    let all: Vec<&[u8]> = pictures.iter().map(Vec::as_slice).collect();
    let data = atom(b"mdat", &all);
    let first = start.len() as u32 + 8;

    let mvhd = atom(b"mvhd", &[&words(&[0, 0, 0, FPS, count, 0x1_0000, 0x0100_0000, 0, 0]), &words(&MATRIX), &words(&[0, 0, 0, 0, 0, 0, 2])]);
    let tkhd = atom(b"tkhd", &[&words(&[0xf, 0, 0, 1, 0, count, 0, 0, 0, 0]), &words(&MATRIX), &words(&[w << 16, h << 16])]);
    let mdhd = atom(b"mdhd", &[&words(&[0, 0, 0, FPS, count, 0])]);
    let handler = |of: &[u8; 4], what: &[u8; 4]| atom(b"hdlr", &[&words(&[0]), of, what, &words(&[0, 0, 0]), &[0]]);
    let vmhd = atom(b"vmhd", &[&words(&[1, 0, 0])]);
    let own = atom(b"alis", &[&words(&[1])]);
    let dinf = atom(b"dinf", &[&atom(b"dref", &[&words(&[0, 1]), &own])]);
    let shape = ((w << 16) | h).to_be_bytes();
    let mut name = [0; 32];
    name[..5].copy_from_slice(b"\x04JPEG");
    // One picture in a sample, 24 bits deep, no table of colours.
    let jpeg = atom(b"jpeg", &[&words(&[0, 1]), &words(&[0, 0, 512, 512]), &shape, &words(&[0x48_0000, 0x48_0000, 0]), &[0, 1], &name, &[0, 24, 0xff, 0xff]]);
    let stsd = atom(b"stsd", &[&words(&[0, 1]), &jpeg]);
    let stts = atom(b"stts", &[&words(&[0, 1, count, 1])]);
    let stsc = atom(b"stsc", &[&words(&[0, 1, 1, count, 1])]);
    let sizes: Vec<u32> = pictures.iter().map(|p| p.len() as u32).collect();
    let stsz = atom(b"stsz", &[&words(&[0, 0, count]), &words(&sizes)]);
    let stco = atom(b"stco", &[&words(&[0, 1, first])]);
    let stbl = atom(b"stbl", &[&stsd, &stts, &stsc, &stsz, &stco]);
    let minf = atom(b"minf", &[&vmhd, &handler(b"dhlr", b"alis"), &dinf, &stbl]);
    let mdia = atom(b"mdia", &[&mdhd, &handler(b"mhlr", b"vide"), &minf]);
    let moov = atom(b"moov", &[&mvhd, &atom(b"trak", &[&tkhd, &mdia])]);
    [start, data, moov].concat()
}

/// The video, in the walk's own folder.
fn video(dir: &Path) -> Result<PathBuf> {
    let mut pictures = Vec::new();
    for n in 0..FRAMES {
        let mut jpeg = Vec::new();
        let rgb = picture(n as f32 / FPS as f32);
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90).encode(&rgb, SIZE[0], SIZE[1], image::ExtendedColorType::Rgb8)?;
        pictures.push(jpeg);
    }
    let file = dir.join("drawn-figure.mov");
    std::fs::write(&file, movie(&pictures, SIZE))?;
    Ok(file)
}

fn act(w: &mut Walk<'_>, act: &Act) -> Result<()> {
    w.app.mocap_act(act).map_err(|why| anyhow!("{act:?}: {why}"))?;
    w.input(super::Step::Wait(3))
}

/// Open the page, let the video go over it, and wait for its take.
fn take(w: &mut Walk<'_>) -> Result<()> {
    let file = video(&w.run.dir)?;
    w.app.mocap_new();
    w.input(super::Step::Wait(3))?;
    ensure!(w.app.mocap_file_drop(&file), "the page did not take the video");
    let read = |w: &Walk<'_>| !w.app.mocap.busy() && !w.app.mocap.looking();
    w.until_for(Duration::from_secs(120), "the video to be read", read)?;
    let said = w.app.mocap.said.clone();
    let taken = w.app.mocap.taken().with_context(|| format!("there is no take of the drawn figure: {said:?}"))?;
    ensure!(taken.take.frames.len() > FRAMES as usize / 2, "most of the frames were lost: {}", taken.take.frames.len());
    ensure!(taken.take.shape == Some(SIZE), "the take has not the shape of its picture");
    Ok(())
}

/// Trim to the action and let the ends go, with Undo in between.
fn clean(w: &mut Walk<'_>) -> Result<()> {
    act(w, &Act::Step { step: Part::CleanUp })?;
    let was = w.app.mocap.clean().cloned().context("no take is in front")?;
    w.click("###mocap-trim")?;
    let trimmed = w.app.mocap.clean().cloned().context("no take is in front")?;
    ensure!(trimmed.trim_start.is_some_and(|at| at > 0.1), "nothing was trimmed from the start: {:?}", w.app.mocap.said);
    w.shortcut(Key::Z, false)?;
    ensure!(w.app.mocap.clean() == Some(&was), "Undo left the trim");
    w.shortcut(Key::Z, true)?;
    ensure!(w.app.mocap.clean() == Some(&trimmed), "Redo lost the trim");
    let set = json!({"smooth_arms": 0.6, "looping": false}).as_object().cloned().unwrap_or_default();
    act(w, &Act::Clean { set })
}

/// Everything short of a character, which only a level has.
#[test]
#[ignore = "needs a Mac that finds bodies and a graphics adapter"]
fn a_video_is_a_take_that_is_trimmed_undone_and_there_again() -> Result<()> {
    walk_bare("mocap-video", |run| {
        let mut kept = None;
        {
            let mut w = run.start(false)?;
            w.step("video", take);
            w.step("clean", clean);
            w.step("name", |w| act(w, &Act::Rename { name: NAME.to_owned() }));
            w.step("no-character", |w| {
                act(w, &Act::Step { step: Part::PutIn })?;
                ensure!(w.app.mocap_put_off().is_some(), "Save is on with nobody to give the clip to");
                Ok(())
            });
            kept = w.app.mocap.clean().cloned().or(kept);
        }
        let mut w = run.start(false)?;
        w.step("reopened", |w| {
            w.app.mocap_new();
            act(w, &Act::Open { name: Some(NAME.to_owned()) })?;
            ensure!(w.app.mocap.clean().cloned() == kept, "what was cleaned is not what was kept");
            let taken = w.app.mocap.taken().context("the take is gone")?;
            ensure!(taken.pictures.is_empty(), "pictures were kept that nobody asked for");
            Ok(())
        });
        Ok(())
    })
}

/// The same video as a clip of Master Chief's, taken out again and put back.
#[test]
#[ignore = "needs a Halo 2 disc, a Mac that finds bodies and a graphics adapter"]
fn a_video_becomes_a_clip_of_his() -> Result<()> {
    let clip_there = |w: &Walk<'_>| -> Result<bool> {
        let graph = w.app.pose.character.as_ref().context("no character")?.graph;
        Ok(w.app.anim_docs(graph).iter().any(|&doc| {
            w.app.anim_doc(doc).is_ok_and(|clip| clip.name() == NAME) && w.app.anim_doc_status(doc).is_ok_and(|status| status.in_package())
        }))
    };
    walk("mocap-clip", |run: &mut Run| {
        let mut w = run.open()?;
        w.app.pairing.level_view.enabled = false;
        w.app.session.build_scenes = false;
        w.level(LEVEL);
        w.step("character", |w| {
            w.shortcut(Key::K, false)?;
            w.input(super::Step::Type(">Pose".into()))?;
            w.key(Key::Enter)?;
            w.until("Master Chief", |w| w.app.pose.character.as_ref().is_some_and(|c| c.name.contains("masterchief")))
        });
        w.step("video", take);
        w.step("clean", clean);
        w.step("name", |w| act(w, &Act::Rename { name: NAME.to_owned() }));
        w.step("joins", |w| {
            w.click("###mocap-next")?;
            ensure!(w.app.mocap.step == Part::PutIn, "the last part did not open");
            w.until("his clip to be worked out", |w| !w.app.mocap.motion.working())?;
            let was = w.app.mocap.joined().clone();
            let set = json!({"blend_in": 10, "legs": "stance"}).as_object().cloned().unwrap_or_default();
            act(w, &Act::Join { set })?;
            ensure!(w.app.mocap.joined().blend_in == 10, "the blend did not change");
            w.shortcut(Key::Z, false)?;
            ensure!(*w.app.mocap.joined() == was, "Undo left the blend");
            w.shortcut(Key::Z, true)
        });
        w.step("save", |w| {
            w.click("###mocap-save")?;
            ensure!(clip_there(w)?, "the package has no such clip: {:?}", w.app.mocap.said);
            Ok(())
        });
        w.step("put-back", |w| {
            w.reveal("pane-mocap-put", "###mocap-put-back")?;
            w.click("###mocap-put-back")?;
            ensure!(!clip_there(w)?, "the clip is still in the package: {:?}", w.app.mocap.said);
            w.reveal("pane-mocap-put", "###mocap-save")?;
            w.click("###mocap-save")?;
            ensure!(clip_there(w)?, "Save did not put it in again: {:?}", w.app.mocap.said);
            Ok(())
        });
        drop(w);

        let mut w = run.open()?;
        w.app.pairing.level_view.enabled = false;
        w.level(LEVEL);
        w.step("reopened", |w| {
            w.app.mocap_new();
            act(w, &Act::Open { name: Some(NAME.to_owned()) })?;
            ensure!(w.app.mocap.joined().blend_in == 10, "how it joins was not kept");
            ensure!(w.app.mocap.put.written.len() == 1, "the page forgot what it wrote");
            Ok(())
        });
        w.step("game", |w| {
            w.hand_over(PACKAGE, json!({"level": LEVEL, "clip": NAME, "verify": "Play this clip in a cinematic on Master Chief. He raises his right hand and waves, and his feet do not slide"}))
        });
        Ok(())
    })
}

#[test]
fn the_movie_is_whole() {
    let pictures = vec![vec![1; 10], vec![2; 20]];
    let bytes = movie(&pictures, [16, 8]);
    let mut at = 0;
    let mut kinds = Vec::new();
    while at < bytes.len() {
        let long = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        kinds.push(bytes[at + 4..at + 8].to_vec());
        at += long;
    }
    assert_eq!(at, bytes.len());
    assert_eq!(kinds, [b"ftyp".to_vec(), b"mdat".to_vec(), b"moov".to_vec()]);
    let first = bytes.windows(4).position(|w| w == b"stco").unwrap() + 12;
    let from = u32::from_be_bytes(bytes[first..first + 4].try_into().unwrap()) as usize;
    assert_eq!(bytes[from..from + 11], [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 2]);
}
