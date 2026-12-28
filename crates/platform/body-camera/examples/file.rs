use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use body_camera::{Event, From, Session};
use mocap::Joint;

fn run() -> Result<(), String> {
    let path = std::env::args_os()
        .nth(1)
        .ok_or("Usage: cargo run -p body-camera --example file -- VIDEO")?;
    let session = Session::start(From::File(PathBuf::from(path)))?;
    loop {
        match session.next() {
            Some(Event::Frame { frame, picture }) => {
                let count = frame.seen.iter().filter(|&&seen| seen > 0.0).count();
                println!(
                    "{:.4}s  {count}/17 joints, {}×{}, hip {:?}",
                    frame.time, picture.width, picture.height, frame.root,
                );
                for joint in Joint::ALL {
                    let i = joint as usize;
                    println!(
                        "  {joint:?}: {:?} at {:?}, seen {:.0}",
                        frame.joints[i], frame.flat[i], frame.seen[i]
                    );
                }
            }
            Some(Event::NobodyThere) => {
                if let Some(sample) = session.take_untracked() {
                    println!("{:.4}s  nobody there", sample.time);
                }
            }
            Some(Event::Ended) => return Ok(()),
            Some(Event::Refused(why)) => return Err(why),
            None => thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn main() -> ExitCode {
    if let Err(why) = run() {
        eprintln!("{why}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
