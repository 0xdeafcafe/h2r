//! Read a local video. The first second is relaxed, the second is open wide.
//! With --inspect, exercise decoding without needing a face in the file.

use std::{path::PathBuf, thread, time::Duration};

use body_camera::From;
use body_camera::face::{Event, Session};
use mocap::face::{Calibration, Channel, Clean, FaceTake, clean};

fn main() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    let path = PathBuf::from(
        args.next()
            .ok_or("Pass a video file, then optionally --inspect.")?,
    );
    let inspect = match args.next() {
        Some(flag) if flag == "--inspect" => true,
        None => false,
        Some(_) => return Err("The only option after the video path is --inspect.".into()),
    };
    if args.next().is_some() {
        return Err("Pass one video file.".into());
    }
    let source = mocap::Source::File(path.display().to_string());
    let session = Session::start(From::File(path))?;
    let mut take = FaceTake {
        source,
        observations: Vec::new(),
        audio: Vec::new(),
    };
    let mut preview = None;
    loop {
        match session.next() {
            Some(Event::Frame {
                observation,
                picture,
            }) => {
                take.observations.push(observation);
                preview = Some((picture.width, picture.height));
            }
            Some(Event::Audio(audio)) => take.audio.push(audio),
            Some(Event::Ended) => break,
            Some(Event::Refused(why)) => return Err(why),
            None => thread::sleep(Duration::from_millis(2)),
        }
    }
    let first = take
        .observations
        .first()
        .ok_or("The video had no frames.")?
        .time;
    let last = take
        .observations
        .last()
        .expect("non-empty observations")
        .time;
    let found = take
        .observations
        .iter()
        .filter(|o| o.face.is_some())
        .count();
    let points = take
        .observations
        .iter()
        .filter_map(|o| o.face.as_ref())
        .map(|face| face.points.all.points.len())
        .max()
        .unwrap_or_default();
    let sound_frames: usize = take.audio.iter().map(|chunk| chunk.pcm.len()).sum();
    eprintln!(
        "{} pictures ({found} faces, {points} landmarks, preview {preview:?}), PTS {first:.6}..{last:.6}, {sound_frames} voice samples",
        take.observations.len(),
    );
    if let Some(chunk) = take.audio.first() {
        eprintln!("Voice starts at PTS {:.6}, {} Hz", chunk.time, chunk.rate);
    }
    if inspect {
        return Ok(());
    }
    let calibration = Calibration::from_observations(&take.observations, first)?;
    let start = first + Calibration::SECONDS;
    let end = take.end_time().expect("non-empty observations");
    let cleaned = clean(
        &take,
        &calibration,
        Clean {
            start,
            end,
            audio: &[],
        },
    )?;
    print!("tick,seconds,guessed");
    for channel in Channel::ALL {
        print!(",{channel:?}");
    }
    println!();
    for (tick, sample) in cleaned.samples.iter().enumerate() {
        print!(
            "{tick},{:.6},{}",
            tick as f64 / f64::from(mocap::FPS),
            sample.guessed
        );
        for channel in Channel::ALL {
            print!(",{:.5}", sample.track.get(channel));
        }
        println!();
    }
    Ok(())
}
