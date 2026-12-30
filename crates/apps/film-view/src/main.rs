//! `film-view --moment FILE.json --size 1280x720 --out FILE.png`: the picture
//! of one moment.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent_proto_render::compare::{Rgba, write_png};
use film_stage::{Backdrop, Moment};
use film_view::{FilmView, How, Iso, Quality};

const USAGE: &str = "film-view --moment FILE.json --size WIDTHxHEIGHT --out FILE.png
    [--disc IMAGE]                the disc, else $H2_DISC
    [--quality quick|good|best]   good without it
    [--opening]                   stands the stage in the view its level opens on,
                                  and says where that is
    [--outline ID] [--marks]      as the editor shows a picked thing and the lights
    [--again N]                   draws it N more times and says how long one takes";

const WAIT: Duration = Duration::from_secs(180);

struct Asked {
    moment: PathBuf,
    size: [u32; 2],
    out: PathBuf,
    disc: PathBuf,
    how: How,
    again: u32,
    opening: bool,
}

fn asked(args: impl Iterator<Item = String>) -> Result<Asked, String> {
    let (mut moment, mut size, mut out, mut how, mut again, mut opening) = (None, None, None, How::default(), 0, false);
    let mut disc = std::env::var_os("H2_DISC").map(PathBuf::from);
    let mut args = args;
    while let Some(arg) = args.next() {
        if arg == "--marks" {
            how.marks = true;
            continue;
        }
        if arg == "--opening" {
            opening = true;
            continue;
        }
        let value = args.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"))?;
        let number = |v: &str| v.parse::<u32>().map_err(|_| format!("{arg}: {v} is not a number"));
        match arg.as_str() {
            "--moment" => moment = Some(PathBuf::from(&value)),
            "--out" => out = Some(PathBuf::from(&value)),
            "--disc" => disc = Some(PathBuf::from(&value)),
            "--again" => again = number(&value)?,
            "--outline" => how.outline = Some(number(&value)?.into()),
            "--size" => {
                let (w, h) = value.split_once('x').ok_or("--size is WIDTHxHEIGHT")?;
                size = Some([number(w)?, number(h)?]);
            }
            "--quality" => {
                how.quality = match value.as_str() {
                    "quick" => Quality::Quick,
                    "good" => Quality::Good,
                    "best" => Quality::Best,
                    _ => return Err(format!("no quality {value}\n{USAGE}")),
                }
            }
            _ => return Err(format!("no such option {arg}\n{USAGE}")),
        }
    }
    Ok(Asked {
        moment: moment.ok_or(USAGE)?,
        size: size.ok_or(USAGE)?,
        out: out.ok_or(USAGE)?,
        disc: disc.ok_or("which disc? --disc IMAGE, or $H2_DISC")?,
        how,
        again,
        opening,
    })
}

fn run() -> Result<(), String> {
    let asked = asked(std::env::args().skip(1))?;
    let text = std::fs::read_to_string(&asked.moment).map_err(|e| format!("{}: {e}", asked.moment.display()))?;
    let mut moment: Moment = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", asked.moment.display()))?;
    let ctx = gfx::GfxContext::headless().map_err(|e| e.to_string())?;
    let mut view = FilmView::new(ctx, Arc::new(Iso::open(&asked.disc)?));
    if asked.opening {
        let Backdrop::Level { map, at, facing } = &mut moment.backdrop else {
            return Err("--opening is for a scene in a level".into());
        };
        (*at, *facing) = view.opening_place(map, WAIT)?;
        println!("the stage stands at {at:?}, facing {facing:.1}");
    }
    let since = Instant::now();
    let mut picture = view.draw_whole(&moment, asked.size, &asked.how, WAIT)?;
    let mut pixels = view.read(&picture)?;
    println!("whole after {} ms", since.elapsed().as_millis());
    if asked.again > 0 {
        let since = Instant::now();
        for _ in 0..asked.again {
            picture = view.draw(&moment, asked.size, &asked.how)?;
            pixels = view.read(&picture)?;
        }
        println!("one picture, drawn and read back: {:.1} ms", since.elapsed().as_secs_f64() * 1000.0 / f64::from(asked.again));
    }
    let [width, height] = picture.size;
    write_png(&asked.out, &Rgba { width, height, pixels }).map_err(|e| e.to_string())?;
    for line in &picture.missing {
        println!("not in it: {line}");
    }
    for line in &picture.without {
        println!("done without: {line}");
    }
    for line in view.level_gaps() {
        println!("the level lacks: {line}");
    }
    println!("{}", asked.out.display());
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_three_scenes_read() {
        for text in [include_str!("../scenes/stage.json"), include_str!("../scenes/close.json"), include_str!("../scenes/level.json")] {
            let moment: Moment = serde_json::from_str(text).unwrap();
            assert_eq!(moment.people.len(), 2);
        }
    }

    #[test]
    fn a_command_needs_its_scene_its_size_and_its_file() {
        let of = |s: &str| asked(s.split(' ').map(str::to_owned));
        let full = of("--moment a.json --size 1080x1920 --out b.png --disc d.iso --quality best --marks --opening").unwrap();
        assert_eq!((full.size, full.how.quality, full.how.marks, full.opening), ([1080, 1920], Quality::Best, true, true));
        assert!(of("--moment a.json --out b.png --disc d.iso").is_err());
        assert!(of("--size big").is_err());
    }
}
